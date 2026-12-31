use std::fs;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};

use plumage_client_app::{Enforcement, MachineSize, ResourceGovernor, ResourceLimit};
use tokio::process::Command;

const KIB_IN_MIB: u64 = 1024;
const BYTES_IN_MIB: u64 = 1024 * 1024;
const PERIOD_MICROS: u64 = 100_000;
const LOW_CPU_WEIGHT: u32 = 20;
const LOW_PRIORITY: &str = "10";

#[derive(Debug, Clone)]
pub struct SystemdGovernor {
    systemctl: PathBuf,
    renice: PathBuf,
    cgroup: PathBuf,
    cgroup_root: PathBuf,
    meminfo: PathBuf,
    cpus: PathBuf,
    tasks: PathBuf,
    process: u32,
}

impl Default for SystemdGovernor {
    fn default() -> Self {
        Self {
            systemctl: PathBuf::from("systemctl"),
            renice: PathBuf::from("renice"),
            cgroup: PathBuf::from("/proc/self/cgroup"),
            cgroup_root: PathBuf::from("/sys/fs/cgroup"),
            meminfo: PathBuf::from("/proc/meminfo"),
            cpus: PathBuf::from("/sys/devices/system/cpu/present"),
            tasks: PathBuf::from("/proc/self/task"),
            process: std::process::id(),
        }
    }
}

fn cgroup_path_of(cgroups: &str) -> Option<&str> {
    cgroups.lines().find_map(|line| line.strip_prefix("0::"))
}

fn service_of(cgroups: &str) -> Option<&str> {
    let last = cgroup_path_of(cgroups)?.rsplit('/').next()?;
    let named = last.len() > ".service".len() && last.ends_with(".service");
    named.then_some(last)
}

fn memory_of_meminfo(meminfo: &str) -> Option<u64> {
    let line = meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?;
    let kib = line.trim().strip_suffix("kB")?.trim();
    match kib.parse::<u64>() {
        Ok(kib) => Some(kib / KIB_IN_MIB),
        Err(_) => None,
    }
}

fn cores_of_range(present: &str) -> Option<u32> {
    let mut total: u32 = 0;
    for part in present.trim().split(',') {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        let (Ok(first), Ok(last)) = (first.trim().parse::<u32>(), last.trim().parse::<u32>())
        else {
            return None;
        };
        total = total.checked_add(last.checked_sub(first)?.checked_add(1)?)?;
    }
    Some(total)
}

fn first_line_of(said: &[u8]) -> Option<String> {
    String::from_utf8_lossy(said)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(ToOwned::to_owned)
}

fn properties(limit: Option<ResourceLimit>) -> [String; 4] {
    match limit {
        Some(limit) => [
            format!("CPUQuota={}%", u64::from(limit.cores.get()) * 100),
            format!("MemoryHigh={}M", limit.memory_mib),
            "MemoryMax=".to_owned(),
            format!("CPUWeight={LOW_CPU_WEIGHT}"),
        ],
        None => [
            "CPUQuota=".to_owned(),
            "MemoryHigh=infinity".to_owned(),
            "MemoryMax=".to_owned(),
            "CPUWeight=".to_owned(),
        ],
    }
}

#[derive(Debug, thiserror::Error)]
enum NotShown {
    #[error("its control group is unknown")]
    NoGroup,
    #[error("{} cannot be read", .0.display())]
    Unreadable(PathBuf),
    #[error("{file} says {shown}, not {expected}")]
    Differs {
        file: String,
        shown: String,
        expected: String,
    },
}

fn shown_in(group: &Path, file: &str, expected: &str, first_word: bool) -> Result<(), NotShown> {
    let path = group.join(file);
    let Ok(text) = fs::read_to_string(&path) else {
        return Err(NotShown::Unreadable(path));
    };
    let text = text.trim();
    let shown = if first_word {
        text.split_whitespace().next().unwrap_or_default()
    } else {
        text
    };
    if shown == expected {
        Ok(())
    } else {
        Err(NotShown::Differs {
            file: file.to_owned(),
            shown: shown.to_owned(),
            expected: expected.to_owned(),
        })
    }
}

impl SystemdGovernor {
    async fn memory_mib(&self) -> Option<u64> {
        if let Ok(meminfo) = fs::read_to_string(&self.meminfo) {
            return memory_of_meminfo(&meminfo);
        }
        let Ok(output) = Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .await
        else {
            return None;
        };
        match String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse::<u64>()
        {
            Ok(bytes) => Some(bytes / BYTES_IN_MIB),
            Err(_) => None,
        }
    }

    async fn cores(&self) -> Option<u32> {
        if let Ok(present) = fs::read_to_string(&self.cpus) {
            return cores_of_range(&present);
        }
        let Ok(output) = Command::new("sysctl")
            .args(["-n", "hw.ncpu"])
            .output()
            .await
        else {
            return None;
        };
        let text = String::from_utf8_lossy(&output.stdout);
        let Ok(cores) = text.trim().parse::<u32>() else {
            return None;
        };
        Some(cores)
    }

    async fn at_low_priority(&self) -> bool {
        let mut tasks: Vec<String> = fs::read_dir(&self.tasks)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        if tasks.is_empty() {
            tasks.push(std::process::id().to_string());
        }
        let output = Command::new(&self.renice)
            .args(["-n", LOW_PRIORITY, "-p"])
            .args(&tasks)
            .output()
            .await;
        matches!(output, Ok(output) if output.status.success())
    }

    async fn soft(&self, limit: Option<ResourceLimit>, why: &str) -> Enforcement {
        if limit.is_none() {
            return Enforcement::Unlimited;
        }
        if self.at_low_priority().await {
            Enforcement::Soft(why.to_owned())
        } else {
            Enforcement::NotEnforced(format!("{why}; low priority could not be set either"))
        }
    }

    async fn is_main_process_of(&self, service: &str) -> bool {
        let output = Command::new(&self.systemctl)
            .args(["--user", "show", "--property=MainPID", "--value", service])
            .output()
            .await;
        let Ok(output) = output else {
            return false;
        };
        let said = String::from_utf8_lossy(&output.stdout);
        output.status.success() && said.trim().parse::<u32>() == Ok(self.process)
    }

    fn read_back(&self, cgroups: &str, limit: Option<ResourceLimit>) -> Result<(), NotShown> {
        let Some(path) = cgroup_path_of(cgroups) else {
            return Err(NotShown::NoGroup);
        };
        let group = self.cgroup_root.join(path.trim_start_matches('/'));
        let (cpu, memory) = match limit {
            Some(limit) => (
                (u64::from(limit.cores.get()) * PERIOD_MICROS).to_string(),
                (limit.memory_mib.get() * BYTES_IN_MIB).to_string(),
            ),
            None => ("max".to_owned(), "max".to_owned()),
        };
        shown_in(&group, "cpu.max", &cpu, true)?;
        shown_in(&group, "memory.high", &memory, false)
    }
}

impl ResourceGovernor for SystemdGovernor {
    async fn machine(&self) -> Option<MachineSize> {
        let cores = NonZeroU32::new(self.cores().await?)?;
        let memory_mib = NonZeroU64::new(self.memory_mib().await?)?;
        Some(MachineSize { cores, memory_mib })
    }

    async fn hold_to(&self, limit: Option<ResourceLimit>) -> Enforcement {
        let Ok(cgroups) = fs::read_to_string(&self.cgroup) else {
            return self
                .soft(
                    limit,
                    "this system has no control groups, which are what hold programs to a limit",
                )
                .await;
        };
        let Some(service) = service_of(&cgroups) else {
            return self
                .soft(
                    limit,
                    "the roost does not run as a systemd service, so nothing can hold it and what it starts to a limit",
                )
                .await;
        };
        if !self.is_main_process_of(service).await {
            return self
                .soft(
                    limit,
                    "the roost is not the main process of its systemd service, so it leaves the service's limits alone",
                )
                .await;
        }
        let output = Command::new(&self.systemctl)
            .args(["--user", "set-property", "--runtime", service])
            .args(properties(limit))
            .output()
            .await;
        let why = match output {
            Err(_) => "systemctl could not be run".to_owned(),
            Ok(output) if output.status.success() => match self.read_back(&cgroups, limit) {
                Ok(()) if limit.is_some() => return Enforcement::Enforced,
                Ok(()) => return Enforcement::Unlimited,
                Err(why) => format!(
                    "systemd accepted the limit but the service's control group does not show it: {why}"
                ),
            },
            Ok(output) => first_line_of(&output.stderr)
                .unwrap_or_else(|| format!("systemctl ended with {}", output.status)),
        };
        if limit.is_none() {
            return Enforcement::NotEnforced(format!("the limit could not be taken away: {why}"));
        }
        self.soft(limit, &why).await
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{Permissions, create_dir_all, read_to_string, set_permissions, write};
    use std::num::{NonZeroU32, NonZeroU64};
    use std::os::unix::fs::PermissionsExt;

    use plumage_client_app::{Enforcement, ResourceGovernor, ResourceLimit};

    use super::{SystemdGovernor, cores_of_range, memory_of_meminfo, service_of};

    const LIMIT: ResourceLimit = ResourceLimit {
        cores: NonZeroU32::new(4).unwrap(),
        memory_mib: NonZeroU64::new(8192).unwrap(),
    };

    const MAIN: u32 = 4242;
    const GROUP: &str =
        "user.slice/user-1000.slice/user@1000.service/app.slice/plumage-roost.service";
    const IN_A_SERVICE: &str =
        "0::/user.slice/user-1000.slice/user@1000.service/app.slice/plumage-roost.service\n";

    fn script(folder: &std::path::Path, name: &str, body: &str) {
        let path = folder.join(name);
        write(
            &path,
            format!(
                "#!/bin/sh\ncd {}\ncase \"$2\" in show) echo {MAIN}; exit 0;; esac\necho \"$*\" >> asked-{name}\n{body}\n",
                folder.display()
            ),
        )
        .unwrap();
        set_permissions(path, Permissions::from_mode(0o755)).unwrap();
    }

    fn pretend(cgroups: &str, systemctl: &str) -> (tempfile::TempDir, SystemdGovernor) {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        write(path("cgroup"), cgroups).unwrap();
        script(folder.path(), "systemctl", systemctl);
        script(folder.path(), "renice", "exit 0");
        write(path("meminfo"), "MemTotal:       32768000 kB\n").unwrap();
        write(path("present"), "0-15\n").unwrap();
        create_dir_all(path("tasks").join("11")).unwrap();
        create_dir_all(path("tasks").join("12")).unwrap();
        create_dir_all(path("root").join(GROUP)).unwrap();
        let governor = SystemdGovernor {
            systemctl: path("systemctl"),
            renice: path("renice"),
            cgroup: path("cgroup"),
            cgroup_root: path("root"),
            meminfo: path("meminfo"),
            cpus: path("present"),
            tasks: path("tasks"),
            process: MAIN,
        };
        (folder, governor)
    }

    fn show(folder: &tempfile::TempDir, file: &str, text: &str) {
        write(folder.path().join("root").join(GROUP).join(file), text).unwrap();
    }

    fn asked(folder: &tempfile::TempDir, name: &str) -> String {
        read_to_string(folder.path().join(format!("asked-{name}")))
            .unwrap()
            .trim()
            .to_owned()
    }

    #[tokio::test]
    async fn holds_its_own_service_softly_for_memory_and_low_in_weight() {
        let (folder, governor) = pretend(IN_A_SERVICE, "exit 0");
        show(&folder, "cpu.max", "400000 100000\n");
        show(&folder, "memory.high", "8589934592\n");
        assert_eq!(governor.hold_to(Some(LIMIT)).await, Enforcement::Enforced);
        assert_eq!(
            asked(&folder, "systemctl"),
            "--user set-property --runtime plumage-roost.service CPUQuota=400% MemoryHigh=8192M MemoryMax= CPUWeight=20"
        );
        assert!(!folder.path().join("asked-renice").exists());
    }

    #[tokio::test]
    async fn takes_the_limit_away_and_says_nothing_holds_it() {
        let (folder, governor) = pretend(IN_A_SERVICE, "exit 0");
        show(&folder, "cpu.max", "max 100000\n");
        show(&folder, "memory.high", "max\n");
        assert_eq!(governor.hold_to(None).await, Enforcement::Unlimited);
        assert_eq!(
            asked(&folder, "systemctl"),
            "--user set-property --runtime plumage-roost.service CPUQuota= MemoryHigh=infinity MemoryMax= CPUWeight="
        );

        show(&folder, "cpu.max", "400000 100000\n");
        let Enforcement::NotEnforced(why) = governor.hold_to(None).await else {
            panic!("a limit that is still shown is not taken away");
        };
        assert!(why.contains("could not be taken away"), "{why}");
    }

    #[tokio::test]
    async fn does_not_say_enforced_when_the_control_group_does_not_show_it() {
        let (folder, governor) = pretend(IN_A_SERVICE, "exit 0");
        show(&folder, "cpu.max", "max 100000\n");
        show(&folder, "memory.high", "8589934592\n");
        let Enforcement::Soft(why) = governor.hold_to(Some(LIMIT)).await else {
            panic!("a limit that is not shown is only soft");
        };
        assert!(why.contains("cpu.max says max, not 400000"), "{why}");

        show(&folder, "cpu.max", "400000 100000\n");
        show(&folder, "memory.high", "max\n");
        let Enforcement::Soft(why) = governor.hold_to(Some(LIMIT)).await else {
            panic!("a limit that is not shown is only soft");
        };
        assert!(why.contains("memory.high says max"), "{why}");

        std::fs::remove_file(folder.path().join("root").join(GROUP).join("cpu.max")).unwrap();
        let Enforcement::Soft(why) = governor.hold_to(Some(LIMIT)).await else {
            panic!("a limit that cannot be read back is only soft");
        };
        assert!(why.contains("cannot be read"), "{why}");
    }

    #[tokio::test]
    async fn falls_back_to_low_priority_and_says_so_where_it_cannot_hold_a_limit() {
        let (folder, governor) = pretend("0::/user.slice/app-kitty.scope\n", "exit 0");
        let Enforcement::Soft(why) = governor.hold_to(Some(LIMIT)).await else {
            panic!("a scope is only softly held");
        };
        assert!(why.contains("does not run as a systemd service"), "{why}");
        assert!(!folder.path().join("asked-systemctl").exists());
        let niced = asked(&folder, "renice");
        assert!(niced.starts_with("-n 10 -p"), "{niced}");
        assert!(niced.contains("11") && niced.contains("12"), "{niced}");
        assert_eq!(governor.hold_to(None).await, Enforcement::Unlimited);

        let (_folder, refused) = pretend(IN_A_SERVICE, "echo Access denied >&2; exit 1");
        let held = refused.hold_to(Some(LIMIT)).await;
        assert_eq!(held, Enforcement::Soft("Access denied".to_owned()));

        let (_folder, silent) = pretend(IN_A_SERVICE, "exit 3");
        let Enforcement::Soft(why) = silent.hold_to(Some(LIMIT)).await else {
            panic!("a failure is only soft");
        };
        assert!(why.starts_with("systemctl ended with"), "{why}");

        let (_folder, mut nowhere) = pretend(IN_A_SERVICE, "exit 0");
        nowhere.systemctl = "/nowhere/systemctl".into();
        let Enforcement::Soft(why) = nowhere.hold_to(Some(LIMIT)).await else {
            panic!("a systemd that cannot be asked is only soft");
        };
        assert!(why.contains("not the main process"), "{why}");

        let (_folder, mut blind) = pretend(IN_A_SERVICE, "exit 0");
        blind.cgroup = "/nowhere/cgroup".into();
        let Enforcement::Soft(why) = blind.hold_to(Some(LIMIT)).await else {
            panic!("no control groups, a soft limit");
        };
        assert!(why.contains("no control groups"), "{why}");

        let (_folder, mut helpless) = pretend("0::/user.slice/app-kitty.scope\n", "exit 0");
        helpless.renice = "/nowhere/renice".into();
        let Enforcement::NotEnforced(why) = helpless.hold_to(Some(LIMIT)).await else {
            panic!("nothing could be done");
        };
        assert!(why.contains("low priority could not be set"), "{why}");
    }

    #[tokio::test]
    async fn leaves_a_service_alone_when_it_is_not_the_main_process() {
        let (folder, mut governor) = pretend(IN_A_SERVICE, "exit 0");
        governor.process = MAIN + 1;
        let Enforcement::Soft(why) = governor.hold_to(Some(LIMIT)).await else {
            panic!("a roost that is not the main process only holds itself softly");
        };
        assert!(why.contains("not the main process"), "{why}");
        assert!(!folder.path().join("asked-systemctl").exists());
        assert!(folder.path().join("asked-renice").exists());
        assert_eq!(governor.hold_to(None).await, Enforcement::Unlimited);
        assert!(!folder.path().join("asked-systemctl").exists());
    }

    #[tokio::test]
    async fn knows_the_size_of_the_machine_not_of_the_service() {
        let (_folder, governor) = pretend(IN_A_SERVICE, "exit 0");
        let size = governor.machine().await.unwrap();
        assert_eq!(size.memory_mib.get(), 32000);
        assert_eq!(size.cores.get(), 16);
    }

    #[test]
    fn reads_the_service_the_memory_and_the_cores_from_what_the_system_says() {
        assert_eq!(service_of(IN_A_SERVICE), Some("plumage-roost.service"));
        assert_eq!(service_of("0::/user.slice/session-2.scope\n"), None);
        assert_eq!(service_of("1:cpu:/old\n"), None);
        assert_eq!(memory_of_meminfo("MemTotal: 2048 kB\n"), Some(2));
        assert_eq!(memory_of_meminfo("MemFree: 2048 kB\n"), None);
        assert_eq!(cores_of_range("0-15\n"), Some(16));
        assert_eq!(cores_of_range("0-3,8-11"), Some(8));
        assert_eq!(cores_of_range("0"), Some(1));
        assert_eq!(cores_of_range("x"), None);
    }
}
