use std::collections::{BTreeSet, HashMap};
use std::ffi::OsString;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nix::sys::signal::{Signal, kill};
use nix::unistd::{Pid, getpgid};
use plumage_client_app::{KnownProcess, SessionMarker, SessionTrace};
use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind};

const POLL: Duration = Duration::from_millis(20);
const KILL_LIMIT: Duration = Duration::from_secs(5);
const EMPTY_LOOKS_TO_BE_SURE: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    pid: u32,
    started: u64,
    parent: Option<u32>,
    group: Option<u32>,
    session: Option<u32>,
    marked: bool,
    running: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Member {
    started: Option<u64>,
    missed: u8,
}

const MISSES_BEFORE_FORGOTTEN: u8 = 3;

#[derive(Debug)]
struct Family(HashMap<u32, Member>);

impl Family {
    fn rooted_at(root: u32) -> Self {
        Self(HashMap::from([(
            root,
            Member {
                started: None,
                missed: 0,
            },
        )]))
    }

    fn verified(known: &[KnownProcess], table: &[Seen]) -> Self {
        let ours: Vec<&Seen> = table
            .iter()
            .filter(|seen| {
                seen.marked
                    || known
                        .iter()
                        .any(|known| known.id == seen.pid && known.started == seen.started)
            })
            .collect();
        let lives_on = |id: u32| {
            !table.iter().any(|seen| seen.pid == id)
                && ours
                    .iter()
                    .any(|seen| seen.group == Some(id) || seen.session == Some(id))
        };
        let gone = known
            .iter()
            .filter(|known| lives_on(known.id))
            .map(|known| (known.id, known.started));
        let alive = ours.iter().map(|seen| (seen.pid, seen.started));
        Self(
            gone.chain(alive)
                .map(|(pid, started)| {
                    (
                        pid,
                        Member {
                            started: Some(started),
                            missed: 0,
                        },
                    )
                })
                .collect(),
        )
    }

    fn known(&self) -> BTreeSet<KnownProcess> {
        self.0
            .iter()
            .filter_map(|(id, member)| {
                member
                    .started
                    .map(|started| KnownProcess { id: *id, started })
            })
            .collect()
    }

    fn absorb(&mut self, table: &[Seen]) -> BTreeSet<u32> {
        self.forget_the_dead(table);
        loop {
            let found: Vec<&Seen> = table
                .iter()
                .filter(|seen| !self.0.contains_key(&seen.pid) && self.claims(seen))
                .collect();
            if found.is_empty() {
                break;
            }
            self.0.extend(found.into_iter().map(|seen| {
                (
                    seen.pid,
                    Member {
                        started: Some(seen.started),
                        missed: 0,
                    },
                )
            }));
        }
        table
            .iter()
            .filter(|seen| seen.running && self.0.contains_key(&seen.pid))
            .map(|seen| seen.pid)
            .collect()
    }

    fn claims(&self, seen: &Seen) -> bool {
        seen.marked
            || [seen.parent, seen.group, seen.session]
                .into_iter()
                .flatten()
                .any(|id| self.0.contains_key(&id))
    }

    fn forget_the_dead(&mut self, table: &[Seen]) {
        let by_pid: HashMap<u32, u64> = table.iter().map(|seen| (seen.pid, seen.started)).collect();
        let leaders: BTreeSet<u32> = table
            .iter()
            .flat_map(|seen| [seen.group, seen.session])
            .flatten()
            .collect();
        self.0.retain(|pid, member| {
            if let Some(now) = by_pid.get(pid) {
                member.missed = 0;
                return member.started.get_or_insert(*now) == now;
            }
            if leaders.contains(pid) {
                return true;
            }
            member.missed += 1;
            member.missed < MISSES_BEFORE_FORGOTTEN
        });
    }
}

#[derive(Debug, Clone)]
pub struct Marker(SessionMarker);

impl Marker {
    pub fn unique() -> Self {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        Self(SessionMarker::new(format!(
            "PLUMAGE_SESSION_{}_{}_{now}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        )))
    }

    pub fn recorded(&self) -> &SessionMarker {
        &self.0
    }

    pub fn name(&self) -> &str {
        self.0.as_str()
    }

    pub const VALUE: &str = "1";

    fn entry(&self) -> OsString {
        format!("{}={}", self.name(), Self::VALUE).into()
    }
}

#[derive(Debug, thiserror::Error)]
#[error("the list of running processes could not be read")]
pub struct Blind;

#[derive(Debug, PartialEq, Eq)]
pub struct Survivors(pub Vec<u32>);

#[derive(Debug)]
pub struct ProcessTree {
    root: Option<u32>,
    marker: Marker,
    family: Mutex<Family>,
    ended: AtomicBool,
}

impl ProcessTree {
    pub fn new(root: u32, marker: Marker) -> Self {
        Self {
            root: Some(root),
            marker,
            family: Mutex::new(Family::rooted_at(root)),
            ended: AtomicBool::new(false),
        }
    }

    pub fn traced(trace: &SessionTrace) -> Result<Self, Blind> {
        let marker = Marker(trace.marker.clone());
        let table = process_table(&marker, UpdateKind::Always)?;
        Ok(Self {
            root: None,
            family: Mutex::new(Family::verified(&trace.processes, &table)),
            marker,
            ended: AtomicBool::new(false),
        })
    }

    pub fn known(&self) -> BTreeSet<KnownProcess> {
        self.family().known()
    }

    fn family(&self) -> MutexGuard<'_, Family> {
        self.family.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn look(&self) -> Result<BTreeSet<u32>, Blind> {
        let mut family = self.family();
        Ok(family.absorb(&process_table(&self.marker, UpdateKind::Always)?))
    }

    pub fn look_without_marks(&self) -> Result<BTreeSet<u32>, Blind> {
        let mut family = self.family();
        Ok(family.absorb(&process_table(&self.marker, UpdateKind::Never)?))
    }

    pub fn end(&self, grace: Duration) -> Result<(), Survivors> {
        if self.ended.load(Ordering::Acquire) {
            return Ok(());
        }
        if let Ok(frozen) = self.freeze() {
            signal(&frozen, Signal::SIGTERM);
            signal(&frozen, Signal::SIGCONT);
            let deadline = Instant::now() + grace;
            while Instant::now() < deadline && self.look().is_ok_and(|alive| !alive.is_empty()) {
                sleep(POLL);
            }
        }
        self.kill()
    }

    pub fn kill(&self) -> Result<(), Survivors> {
        if self.ended.load(Ordering::Acquire) {
            return Ok(());
        }
        let deadline = Instant::now() + KILL_LIMIT;
        let mut empty_looks = 0;
        let mut last_seen: BTreeSet<u32> = self.root.into_iter().collect();
        while Instant::now() < deadline {
            match self.freeze() {
                Ok(frozen) if frozen.is_empty() => {
                    empty_looks += 1;
                    if empty_looks == EMPTY_LOOKS_TO_BE_SURE {
                        self.ended.store(true, Ordering::Release);
                        return Ok(());
                    }
                }
                Ok(frozen) => {
                    empty_looks = 0;
                    signal(&frozen, Signal::SIGKILL);
                    last_seen = frozen;
                }
                Err(Blind) => signal(&last_seen, Signal::SIGKILL),
            }
            sleep(Duration::from_millis(1));
        }
        Err(Survivors(last_seen.into_iter().collect()))
    }

    fn freeze(&self) -> Result<BTreeSet<u32>, Blind> {
        let deadline = Instant::now() + KILL_LIMIT;
        let mut frozen = BTreeSet::new();
        loop {
            let alive = self.look()?;
            let new: BTreeSet<u32> = alive.difference(&frozen).copied().collect();
            if new.is_empty() || Instant::now() >= deadline {
                return Ok(alive);
            }
            signal(&new, Signal::SIGSTOP);
            frozen.extend(new);
        }
    }
}

fn signal(pids: &BTreeSet<u32>, signal: Signal) {
    for pid in pids.iter().filter_map(|pid| to_pid(*pid)) {
        match kill(pid, signal) {
            Ok(()) | Err(_) => {}
        }
    }
}

fn to_pid(pid: u32) -> Option<Pid> {
    match i32::try_from(pid) {
        Ok(pid @ 2..) => Some(Pid::from_raw(pid)),
        Ok(_) | Err(_) => None,
    }
}

fn group_of(pid: u32) -> Option<u32> {
    match getpgid(Some(to_pid(pid)?)) {
        Ok(group) => Some(group.as_raw().unsigned_abs()),
        Err(_) => None,
    }
}

fn process_table(marker: &Marker, environments: UpdateKind) -> Result<Vec<Seen>, Blind> {
    let mut system = System::new().map_err(|_unsupported| Blind)?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .without_tasks()
            .with_environ(environments),
    );
    if system.processes().is_empty() {
        return Err(Blind);
    }
    let entry = marker.entry();
    let this_roost = std::process::id();
    Ok(system
        .processes()
        .iter()
        .filter(|(pid, _)| pid.as_u32() != this_roost)
        .map(|(pid, process)| Seen {
            pid: pid.as_u32(),
            started: process.start_time(),
            parent: process.parent().map(sysinfo::Pid::as_u32),
            group: group_of(pid.as_u32()),
            session: process.session_id().map(sysinfo::Pid::as_u32),
            marked: process.environ().contains(&entry),
            running: process.status() != ProcessStatus::Zombie,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use plumage_client_app::KnownProcess;

    use super::{Family, Seen};

    fn process(pid: u32, parent: u32, group: u32, session: u32) -> Seen {
        Seen {
            pid,
            started: 1,
            parent: Some(parent),
            group: Some(group),
            session: Some(session),
            marked: false,
            running: true,
        }
    }

    fn pids<const N: usize>(pids: [u32; N]) -> BTreeSet<u32> {
        BTreeSet::from(pids)
    }

    #[test]
    fn follows_parents_groups_sessions_and_marks() {
        let mut family = Family::rooted_at(100);
        let table = [
            process(1, 0, 1, 1),
            process(50, 1, 50, 50),
            process(100, 50, 100, 50),
            process(101, 100, 101, 50),
            process(102, 1, 101, 50),
            process(103, 101, 103, 103),
            process(104, 1, 104, 103),
            Seen {
                marked: true,
                ..process(105, 1, 105, 105)
            },
            process(106, 1, 106, 106),
        ];
        assert_eq!(family.absorb(&table), pids([100, 101, 102, 103, 104, 105]));
    }

    #[test]
    fn remembers_a_child_whose_parent_has_gone() {
        let mut family = Family::rooted_at(100);
        family.absorb(&[process(100, 1, 100, 1), process(101, 100, 101, 101)]);
        assert_eq!(family.absorb(&[process(101, 1, 101, 101)]), pids([101]));
    }

    #[test]
    fn finds_what_is_left_of_a_group_after_its_leader_has_gone() {
        let mut family = Family::rooted_at(100);
        family.absorb(&[process(100, 1, 100, 1)]);
        for _ in 0..10 {
            assert_eq!(family.absorb(&[process(101, 1, 100, 1)]), pids([101]));
        }
    }

    #[test]
    fn leaves_a_stranger_with_a_reused_number_alone() {
        let mut family = Family::rooted_at(100);
        family.absorb(&[process(100, 1, 100, 1), process(101, 100, 100, 1)]);
        let stranger = Seen {
            started: 2,
            ..process(101, 1, 101, 101)
        };
        let table = [
            process(100, 1, 100, 1),
            stranger,
            process(102, 101, 101, 101),
        ];
        assert_eq!(family.absorb(&table), pids([100]));
    }

    #[test]
    fn forgets_numbers_nobody_uses_so_they_cannot_match_a_stranger_later() {
        let mut family = Family::rooted_at(100);
        family.absorb(&[process(100, 1, 100, 1), process(101, 100, 101, 101)]);
        for _ in 0..3 {
            family.absorb(&[process(100, 1, 100, 1)]);
        }
        let table = [process(100, 1, 100, 1), process(200, 1, 101, 101)];
        assert_eq!(family.absorb(&table), pids([100]));
    }

    #[test]
    fn does_not_count_a_zombie_as_running() {
        let mut family = Family::rooted_at(100);
        let zombie = Seen {
            running: false,
            ..process(100, 1, 100, 1)
        };
        assert_eq!(family.absorb(&[zombie]), BTreeSet::new());
    }
    fn known<const N: usize>(processes: [(u32, u64); N]) -> Vec<KnownProcess> {
        processes
            .map(|(id, started)| KnownProcess { id, started })
            .to_vec()
    }

    #[test]
    fn a_trace_finds_what_is_left_by_number_and_start_or_by_mark() {
        let table = [
            process(1, 0, 1, 1),
            process(101, 1, 100, 1),
            process(102, 1, 100, 1),
            process(103, 101, 103, 103),
            Seen {
                marked: true,
                ..process(300, 1, 300, 300)
            },
            process(400, 1, 400, 400),
        ];
        let mut family = Family::verified(&known([(100, 1), (101, 1)]), &table);
        assert_eq!(family.absorb(&table), pids([101, 102, 103, 300]));
    }

    #[test]
    fn a_trace_never_claims_a_stranger_with_a_reused_number_or_group() {
        let table = [
            Seen {
                started: 2,
                ..process(101, 1, 101, 101)
            },
            process(102, 101, 101, 101),
            process(201, 1, 200, 200),
        ];
        let mut family = Family::verified(&known([(101, 1), (200, 1)]), &table);
        assert_eq!(family.absorb(&table), BTreeSet::new());
        assert_eq!(family.known(), BTreeSet::new());
    }
}
