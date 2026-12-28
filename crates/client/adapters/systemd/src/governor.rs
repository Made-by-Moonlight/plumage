use std::fs;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::PathBuf;
use std::thread::available_parallelism;

use plumage_client_app::{Enforcement, MachineSize, ResourceGovernor, ResourceLimit};
use tokio::process::Command;

const KIB_IN_MIB: u64 = 1024;
const BYTES_IN_MIB: u64 = 1024 * 1024;

#[derive(Debug, Clone)]
pub struct SystemdGovernor {
    systemctl: PathBuf,
    cgroup: PathBuf,
    meminfo: PathBuf,
}

impl Default for SystemdGovernor {
    fn default() -> Self {
        Self {
            systemctl: PathBuf::from("systemctl"),
            cgroup: PathBuf::from("/proc/self/cgroup"),
            meminfo: PathBuf::from("/proc/meminfo"),
        }
    }
}

fn service_of(cgroups: &str) -> Option<&str> {
    let path = cgroups.lines().find_map(|line| line.strip_prefix("0::"))?;
    let last = path.rsplit('/').next()?;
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

fn not_held(why: &str) -> Enforcement {
    Enforcement::NotEnforced(why.to_owned())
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
}

impl ResourceGovernor for SystemdGovernor {
    async fn machine(&self) -> Option<MachineSize> {
        let Ok(cores) = available_parallelism() else {
            return None;
        };
        let Ok(cores) = u32::try_from(cores.get()) else {
            return None;
        };
        let cores = NonZeroU32::new(cores)?;
        let memory_mib = NonZeroU64::new(self.memory_mib().await?)?;
        Some(MachineSize { cores, memory_mib })
    }

    async fn hold_to(&self, limit: ResourceLimit) -> Enforcement {
        let Ok(cgroups) = fs::read_to_string(&self.cgroup) else {
            return not_held(
                "this system has no control groups, which are what hold programs to a limit",
            );
        };
        let Some(service) = service_of(&cgroups) else {
            return not_held(
                "the roost does not run as a systemd service, so nothing can hold it and what it starts to a limit",
            );
        };
        let quota = format!("CPUQuota={}%", u64::from(limit.cores.get()) * 100);
        let memory = format!("MemoryMax={}M", limit.memory_mib);
        let output = Command::new(&self.systemctl)
            .args(["--user", "set-property", "--runtime", service])
            .args([quota, memory])
            .output()
            .await;
        match output {
            Err(_) => not_held("systemctl could not be run"),
            Ok(output) if output.status.success() => Enforcement::Enforced,
            Ok(output) => {
                let said = String::from_utf8_lossy(&output.stderr);
                let first = said.lines().map(str::trim).find(|line| !line.is_empty());
                Enforcement::NotEnforced(first.map_or_else(
                    || format!("systemctl ended with {}", output.status),
                    ToOwned::to_owned,
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{Permissions, read_to_string, set_permissions, write};
    use std::num::{NonZeroU32, NonZeroU64};
    use std::os::unix::fs::PermissionsExt;

    use plumage_client_app::{Enforcement, ResourceGovernor, ResourceLimit};

    use super::{SystemdGovernor, memory_of_meminfo, service_of};

    fn limit() -> ResourceLimit {
        ResourceLimit {
            cores: NonZeroU32::new(4).unwrap(),
            memory_mib: NonZeroU64::new(8192).unwrap(),
        }
    }

    fn pretend(cgroups: &str, script: &str) -> (tempfile::TempDir, SystemdGovernor) {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        write(path("cgroup"), cgroups).unwrap();
        write(
            path("systemctl"),
            format!(
                "#!/bin/sh\ncd {}\necho \"$*\" >> asked\n{script}\n",
                folder.path().display()
            ),
        )
        .unwrap();
        set_permissions(path("systemctl"), Permissions::from_mode(0o755)).unwrap();
        write(path("meminfo"), "MemTotal:       32768000 kB\n").unwrap();
        let governor = SystemdGovernor {
            systemctl: path("systemctl"),
            cgroup: path("cgroup"),
            meminfo: path("meminfo"),
        };
        (folder, governor)
    }

    const IN_A_SERVICE: &str =
        "0::/user.slice/user-1000.slice/user@1000.service/app.slice/plumage-roost.service\n";

    #[tokio::test]
    async fn holds_its_own_service_to_cores_and_memory() {
        let (folder, governor) = pretend(IN_A_SERVICE, "exit 0");
        assert_eq!(governor.hold_to(limit()).await, Enforcement::Enforced);
        let asked = read_to_string(folder.path().join("asked")).unwrap();
        assert_eq!(
            asked.trim(),
            "--user set-property --runtime plumage-roost.service CPUQuota=400% MemoryMax=8192M"
        );
    }

    #[tokio::test]
    async fn says_why_it_cannot_hold_anything_to_a_limit() {
        let (folder, governor) = pretend("0::/user.slice/app-kitty.scope\n", "exit 0");
        let Enforcement::NotEnforced(why) = governor.hold_to(limit()).await else {
            panic!("a scope is not held");
        };
        assert!(why.contains("does not run as a systemd service"), "{why}");
        assert!(!folder.path().join("asked").exists());

        let (_folder, refused) = pretend(IN_A_SERVICE, "echo Access denied >&2; exit 1");
        let held = refused.hold_to(limit()).await;
        assert_eq!(held, Enforcement::NotEnforced("Access denied".to_owned()));

        let (_folder, silent) = pretend(IN_A_SERVICE, "exit 3");
        let Enforcement::NotEnforced(why) = silent.hold_to(limit()).await else {
            panic!("a failure is not held");
        };
        assert!(why.starts_with("systemctl ended with"), "{why}");

        let (_folder, mut nowhere) = pretend(IN_A_SERVICE, "exit 0");
        nowhere.systemctl = "/nowhere/systemctl".into();
        let held = nowhere.hold_to(limit()).await;
        assert_eq!(
            held,
            Enforcement::NotEnforced("systemctl could not be run".to_owned())
        );

        let (_folder, mut blind) = pretend(IN_A_SERVICE, "exit 0");
        blind.cgroup = "/nowhere/cgroup".into();
        let Enforcement::NotEnforced(why) = blind.hold_to(limit()).await else {
            panic!("no control groups, no limit");
        };
        assert!(why.contains("no control groups"), "{why}");
    }

    #[tokio::test]
    async fn knows_the_size_of_the_machine() {
        let (_folder, governor) = pretend(IN_A_SERVICE, "exit 0");
        let size = governor.machine().await.unwrap();
        assert_eq!(size.memory_mib.get(), 32000);
        assert!(size.cores.get() >= 1);
    }

    #[test]
    fn reads_the_service_and_the_memory_from_what_the_system_says() {
        assert_eq!(service_of(IN_A_SERVICE), Some("plumage-roost.service"));
        assert_eq!(service_of("0::/user.slice/session-2.scope\n"), None);
        assert_eq!(service_of("1:cpu:/old\n"), None);
        assert_eq!(memory_of_meminfo("MemTotal: 2048 kB\n"), Some(2));
        assert_eq!(memory_of_meminfo("MemFree: 2048 kB\n"), None);
    }
}
