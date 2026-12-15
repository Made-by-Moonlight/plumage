mod client;
mod server;
mod wire;

use std::path::{Path, PathBuf};

pub use client::RoostSocket;
pub use server::serve;

pub const SOCKET: &str = "ask.sock";

pub fn run_folder(home: &Path) -> PathBuf {
    home.join("run")
}

pub fn default_home(variable: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let set = |name| variable(name).filter(|path| path.is_absolute());
    set("XDG_DATA_HOME")
        .or_else(|| set("HOME").map(|home| home.join(".local/share")))
        .map(|data| data.join("plumage"))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::default_home;

    #[test]
    fn the_roost_lives_with_the_users_other_data() {
        let env = |pairs: &'static [(&str, &str)]| {
            move |name: &str| {
                let found = pairs.iter().find(|(known, _)| *known == name);
                found.map(|(_, value)| PathBuf::from(value))
            }
        };
        assert_eq!(
            default_home(env(&[("HOME", "/home/me")])).as_deref(),
            Some(Path::new("/home/me/.local/share/plumage"))
        );
        assert_eq!(
            default_home(env(&[("HOME", "/home/me"), ("XDG_DATA_HOME", "/data")])).as_deref(),
            Some(Path::new("/data/plumage"))
        );
        assert_eq!(default_home(env(&[("HOME", "")])), None);
    }
}
