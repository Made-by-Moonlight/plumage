use std::path::{Path, PathBuf};

use crate::{SystemdUnits, Unit};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "{entry:?} does not name a service; write server=, roost= or icon= and the whole path of a \
     .service file, with a colon between them"
)]
pub struct BadServices {
    entry: String,
}

fn unit(path: &str) -> Option<Unit> {
    let file = Path::new(path);
    let name = file.file_name()?.to_str()?;
    let is_a_unit =
        file.is_absolute() && name.len() > ".service".len() && name.ends_with(".service");
    is_a_unit.then(|| Unit {
        name: name.to_owned(),
        file: file.to_owned(),
    })
}

impl SystemdUnits {
    pub fn from_list(list: &str) -> Result<Self, BadServices> {
        let mut units = Self {
            server: None,
            roost: None,
            icon: None,
            systemctl: PathBuf::from("systemctl"),
        };
        for entry in list.split(':').filter(|entry| !entry.is_empty()) {
            let bad = || BadServices {
                entry: entry.to_owned(),
            };
            let (program, path) = entry.split_once('=').ok_or_else(bad)?;
            let place = match program {
                "server" => &mut units.server,
                "roost" => &mut units.roost,
                "icon" => &mut units.icon,
                _ => return Err(bad()),
            };
            *place = Some(unit(path).ok_or_else(bad)?);
        }
        Ok(units)
    }
}

#[cfg(test)]
mod tests {
    use crate::SystemdUnits;

    #[test]
    fn reads_the_services_that_the_package_names() {
        let units = SystemdUnits::from_list("roost=/opt/a.service:icon=/opt/b.service").unwrap();
        assert_eq!(units.server, None);
        assert_eq!(units.roost.unwrap().name, "a.service");
        assert_eq!(units.icon.unwrap().file.to_str(), Some("/opt/b.service"));
        for wrong in [
            "roost",
            "roost=a.service",
            "roost=/opt/a.timer",
            "roost=/opt/.service",
            "dragon=/opt/a.service",
        ] {
            let error = SystemdUnits::from_list(&format!("icon=/opt/b.service:{wrong}"));
            assert!(
                error
                    .unwrap_err()
                    .to_string()
                    .starts_with(&format!("{wrong:?}"))
            );
        }
    }
}
