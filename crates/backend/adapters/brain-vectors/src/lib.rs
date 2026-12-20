use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};

use plumage_backend_app::{Cached, VectorCache, VectorCacheError};
use plumage_kernel::{EntryName, Fault};

#[derive(Debug, thiserror::Error)]
enum Trouble {
    #[error("cannot {action} {path}")]
    Io {
        action: &'static str,
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("line {line} of {path} is not a stored vector")]
    Unreadable { line: usize, path: PathBuf },
}

fn unavailable(trouble: Trouble) -> VectorCacheError {
    VectorCacheError::Unavailable(Fault::new(trouble))
}

fn io(action: &'static str, path: &Path, source: io::Error) -> VectorCacheError {
    unavailable(Trouble::Io {
        action,
        path: path.to_owned(),
        source,
    })
}

fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
}

fn unescaped(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

fn line_of(cached: &Cached) -> String {
    let numbers: Vec<String> = cached.vector.iter().map(f32::to_string).collect();
    format!(
        "{}\t{}\t{}\n",
        cached.name,
        escaped(&cached.text),
        numbers.join(" ")
    )
}

fn cached_of(line: &str) -> Option<Cached> {
    let mut fields = line.splitn(3, '\t');
    let (Some(name), Some(text), Some(numbers)) = (fields.next(), fields.next(), fields.next())
    else {
        return None;
    };
    let Ok(name) = EntryName::parse(name) else {
        return None;
    };
    let mut vector = Vec::new();
    for number in numbers.split_whitespace() {
        match number.parse::<f32>() {
            Ok(number) => vector.push(number),
            Err(_) => return None,
        }
    }
    Some(Cached {
        name,
        text: unescaped(text),
        vector,
    })
}

#[derive(Debug)]
pub struct FolderVectors {
    file: PathBuf,
}

impl FolderVectors {
    pub fn new(file: impl Into<PathBuf>) -> Self {
        Self { file: file.into() }
    }

    async fn read(&self) -> Result<Vec<Cached>, VectorCacheError> {
        let content = match tokio::fs::read_to_string(&self.file).await {
            Ok(content) => content,
            Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(io("read", &self.file, source)),
        };
        content
            .lines()
            .enumerate()
            .map(|(index, line)| {
                cached_of(line).ok_or_else(|| {
                    unavailable(Trouble::Unreadable {
                        line: index + 1,
                        path: self.file.clone(),
                    })
                })
            })
            .collect()
    }

    async fn replace(&self, vectors: &[Cached]) -> Result<(), VectorCacheError> {
        if let Some(parent) = self.file.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|source| io("create", parent, source))?;
        }
        let partial = self.file.with_extension("part");
        let content: String = vectors.iter().map(line_of).collect();
        tokio::fs::write(&partial, content)
            .await
            .map_err(|source| io("write", &partial, source))?;
        tokio::fs::rename(&partial, &self.file)
            .await
            .map_err(|source| io("replace", &self.file, source))
    }
}

impl VectorCache for FolderVectors {
    fn load(&self) -> impl Future<Output = Result<Vec<Cached>, VectorCacheError>> + Send {
        self.read()
    }

    fn save(
        &self,
        vectors: &[Cached],
    ) -> impl Future<Output = Result<(), VectorCacheError>> + Send {
        self.replace(vectors)
    }
}
