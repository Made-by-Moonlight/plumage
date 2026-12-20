use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use plumage_kernel::EntryName;

use crate::trouble::Trouble;

const FILE: &str = ".plumage-state";
const NO_ETAG: &str = "-";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct State {
    pub manifest_etag: Option<String>,
    pub pages: BTreeMap<EntryName, String>,
}

impl State {
    pub async fn load(dir: &Path) -> Result<Self, Trouble> {
        let path = dir.join(FILE);
        let text = match tokio::fs::read_to_string(&path).await {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(Trouble::io("read", &path, error)),
        };
        let mut lines = text.lines();
        let manifest_etag = lines
            .next()
            .filter(|etag| *etag != NO_ETAG)
            .map(str::to_owned);
        let pages = lines
            .filter_map(|line| {
                let (name, etag) = line.split_once('\t')?;
                Some((EntryName::from_file_stem(name)?, etag.to_owned()))
            })
            .collect();
        Ok(Self {
            manifest_etag,
            pages,
        })
    }

    pub async fn save(&self, dir: &Path) -> Result<(), Trouble> {
        let path = dir.join(FILE);
        let mut lines = vec![
            self.manifest_etag
                .clone()
                .unwrap_or_else(|| NO_ETAG.to_owned()),
        ];
        lines.extend(
            self.pages
                .iter()
                .map(|(name, etag)| format!("{name}\t{etag}")),
        );
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|error| Trouble::io("create", dir, error))?;
        tokio::fs::write(&path, lines.join("\n"))
            .await
            .map_err(|error| Trouble::io("write", &path, error))
    }
}

pub fn parse_manifest(text: &str) -> Result<BTreeMap<EntryName, String>, Trouble> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            line.split_once('\t')
                .and_then(|(name, etag)| Some((EntryName::from_file_stem(name)?, etag.to_owned())))
                .ok_or_else(|| Trouble::ManifestLine(line.to_owned()))
        })
        .collect()
}

pub fn render_manifest(pages: &BTreeMap<EntryName, String>) -> String {
    pages
        .iter()
        .flat_map(|(name, etag)| {
            [
                name.to_string(),
                "\t".to_owned(),
                etag.clone(),
                "\n".to_owned(),
            ]
        })
        .collect()
}
