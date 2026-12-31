use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct Info {
    formulae: Vec<Formula>,
}

#[derive(Debug, Deserialize)]
struct Formula {
    versions: Versions,
}

#[derive(Debug, Deserialize)]
struct Versions {
    stable: String,
}

pub fn read(said: &[u8]) -> Result<Info, serde_json::Error> {
    serde_json::from_slice(said)
}

pub fn version(info: &Info) -> Option<String> {
    info.formulae
        .first()
        .map(|formula| formula.versions.stable.clone())
}

#[cfg(test)]
mod tests {
    use super::{read, version};

    #[test]
    fn names_the_version_that_the_formula_offers_without_its_revision() {
        let said = br#"{"formulae":[{"name":"plumage","versions":{"stable":"0.9.0","bottle":true},"revision":1,"installed":[]}],"casks":[]}"#;
        assert_eq!(version(&read(said).unwrap()).as_deref(), Some("0.9.0"));
        let none = br#"{"formulae":[],"casks":[]}"#;
        assert_eq!(version(&read(none).unwrap()), None);
        assert!(read(b"Error: no such formula").is_err());
    }
}
