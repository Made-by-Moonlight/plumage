use plumage_client_app::Release;
use serde::Deserialize;

use crate::PACKAGES;

#[derive(Debug, Deserialize)]
pub struct Outdated {
    formulae: Vec<Formula>,
}

#[derive(Debug, Deserialize)]
struct Formula {
    name: String,
    current_version: String,
    #[serde(default)]
    pinned: bool,
}

pub fn read(said: &[u8]) -> Result<Outdated, serde_json::Error> {
    serde_json::from_slice(said)
}

fn short(name: &str) -> &str {
    name.rsplit_once('/').map_or(name, |(_, short)| short)
}

pub fn release(outdated: &Outdated) -> Option<Release> {
    let ours = |package: &&str| {
        let formulae = outdated.formulae.iter();
        formulae
            .filter(|formula| !formula.pinned)
            .find(|formula| short(&formula.name) == *package)
    };
    let first = PACKAGES.iter().find_map(ours);
    first.map(|formula| Release {
        version: formula.current_version.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::{read, release};

    #[test]
    fn names_the_release_that_plumage_s_own_packages_bring() {
        let said = br#"{"formulae":[
            {"name":"plumage-claude","installed_versions":["0.8.2"],"current_version":"0.9.0","pinned":false},
            {"name":"made-by-moonlight/tap/plumage","installed_versions":["0.8.2"],"current_version":"0.9.0_1","pinned":false}
        ],"casks":[]}"#;
        let found = release(&read(said).unwrap()).unwrap();
        assert_eq!(found.version, "0.9.0_1");
        let none = br#"{"formulae":[],"casks":[]}"#;
        assert_eq!(release(&read(none).unwrap()), None);
        let pinned =
            br#"{"formulae":[{"name":"plumage","current_version":"0.9.0","pinned":true}]}"#;
        assert_eq!(release(&read(pinned).unwrap()), None);
        assert!(read(b"Error: no such formula").is_err());
    }
}
