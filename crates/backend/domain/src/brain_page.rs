use plumage_kernel::{CommitId, Line, Prose, RepoName, Tag};

use crate::brain::{Entry, EntryDraft, EntryError, EntryKind};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PageError {
    #[error("the page does not start with front matter between `---` lines")]
    MissingFrontMatter,
    #[error("the front matter is never closed by a `---` line")]
    UnclosedFrontMatter,
    #[error("the front matter line {0:?} is not `key: value` or a list item")]
    UnreadableLine(String),
    #[error("the front matter has no `{0}`")]
    MissingField(&'static str),
    #[error("`{field}` is not usable: {reason}")]
    BadField { field: &'static str, reason: String },
    #[error(transparent)]
    Entry(EntryError),
}

const FENCE: &str = "---";
const SEE_ALSO: &str = "See also:";

fn kind_word(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Decision => "decision",
        EntryKind::Feature => "feature",
        EntryKind::Lesson => "lesson",
        EntryKind::Repo => "repo",
    }
}

fn kind_of(word: &str) -> Option<EntryKind> {
    [
        EntryKind::Decision,
        EntryKind::Feature,
        EntryKind::Lesson,
        EntryKind::Repo,
    ]
    .into_iter()
    .find(|kind| kind_word(*kind) == word)
}

fn needs_quotes(value: &str) -> bool {
    value.starts_with(|c: char| "*&!|>'\"%@`[]{}#,-?:".contains(c))
        || value.contains(": ")
        || value.contains(" #")
        || value.ends_with(':')
        || value.starts_with(char::is_whitespace)
        || value.ends_with(char::is_whitespace)
}

fn quoted(value: &str) -> String {
    if needs_quotes(value) {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        value.to_owned()
    }
}

fn unquoted(value: &str) -> String {
    let value = value.trim();
    match value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    {
        Some(inner) => inner.replace("\\\"", "\"").replace("\\\\", "\\"),
        None => value
            .strip_prefix('\'')
            .and_then(|rest| rest.strip_suffix('\''))
            .unwrap_or(value)
            .to_owned(),
    }
}

fn list<'a>(key: &str, items: impl Iterator<Item = &'a str>) -> Vec<String> {
    let items: Vec<String> = items.map(|item| format!("  - {}", quoted(item))).collect();
    if items.is_empty() {
        return vec![format!("{key}: []")];
    }
    [format!("{key}:")].into_iter().chain(items).collect()
}

fn wikilinks(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else { break };
        let target = after[..end].split('|').next().unwrap_or_default().trim();
        if !target.is_empty() && !found.iter().any(|seen| seen == target) {
            found.push(target.to_owned());
        }
        rest = &after[end + 2..];
    }
    found
}

pub fn render_page(entry: &Entry) -> String {
    let named = wikilinks(entry.text.as_str());
    let unnamed: Vec<String> = entry
        .links
        .iter()
        .filter(|link| !named.iter().any(|name| name == link.as_str()))
        .map(|link| format!("[[{link}]]"))
        .collect();
    let mut lines = vec![FENCE.to_owned(), format!("kind: {}", kind_word(entry.kind))];
    lines.extend(list("repos", entry.repos.iter().map(RepoName::as_str)));
    lines.extend(list("paths", entry.paths.iter().map(Line::as_str)));
    lines.extend(list("tags", entry.tags.iter().map(Tag::as_str)));
    if let Some(commit) = &entry.confirmed_by {
        lines.push(format!("confirmed-at: {}", commit.as_str()));
    }
    lines.push(format!("stale: {}", entry.stale));
    if entry.retired {
        lines.push("retired: true".to_owned());
    }
    lines.extend([
        FENCE.to_owned(),
        String::new(),
        entry.text.as_str().to_owned(),
    ]);
    if !unnamed.is_empty() {
        lines.extend([String::new(), format!("{SEE_ALSO} {}", unnamed.join(", "))]);
    }
    lines.push(String::new());
    lines.join("\n")
}

enum Value {
    One(String),
    Many(Vec<String>),
}

fn front_matter(lines: &[&str]) -> Result<Vec<(String, Value)>, PageError> {
    let mut fields: Vec<(String, Value)> = Vec::new();
    for raw in lines {
        let line = raw.trim_end();
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if let Some(item) = line.trim_start().strip_prefix("- ") {
            match fields.last_mut() {
                Some((_, Value::Many(items))) => items.push(unquoted(item)),
                Some((_, Value::One(_))) | None => {
                    return Err(PageError::UnreadableLine(line.to_owned()));
                }
            }
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            return Err(PageError::UnreadableLine(line.to_owned()));
        };
        let value = value.trim();
        let parsed = if value.is_empty() {
            Value::Many(Vec::new())
        } else if let Some(inner) = value
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            Value::Many(
                inner
                    .split(',')
                    .map(unquoted)
                    .filter(|item| !item.is_empty())
                    .collect(),
            )
        } else {
            Value::One(unquoted(value))
        };
        fields.push((key.trim().to_owned(), parsed));
    }
    Ok(fields)
}

struct Fields(Vec<(String, Value)>);

impl Fields {
    fn find(&self, key: &str) -> Option<&Value> {
        self.0
            .iter()
            .find_map(|(name, value)| (name == key).then_some(value))
    }

    fn one(&self, key: &'static str) -> Result<Option<&str>, PageError> {
        match self.find(key) {
            None => Ok(None),
            Some(Value::One(value)) => Ok(Some(value)),
            Some(Value::Many(_)) => Err(PageError::BadField {
                field: key,
                reason: "it should be a single value".to_owned(),
            }),
        }
    }

    fn many<T, E: ToString>(
        &self,
        key: &'static str,
        parse: impl Fn(&str) -> Result<T, E>,
    ) -> Result<Vec<T>, PageError> {
        let bad = |reason: String| PageError::BadField { field: key, reason };
        match self.find(key) {
            None => Ok(Vec::new()),
            Some(Value::One(value)) => parse(value)
                .map(|item| vec![item])
                .map_err(|why| bad(why.to_string())),
            Some(Value::Many(items)) => items
                .iter()
                .map(|item| parse(item).map_err(|why| bad(why.to_string())))
                .collect(),
        }
    }
}

fn is_see_also(line: &str) -> bool {
    line.strip_prefix(SEE_ALSO).is_some_and(|rest| {
        let rest = rest.trim();
        !rest.is_empty()
            && rest
                .split(',')
                .all(|part| part.trim().starts_with("[[") && part.trim().ends_with("]]"))
    })
}

pub fn parse_page(source: &str) -> Result<Entry, PageError> {
    let source = source.replace("\r\n", "\n");
    let source = source.strip_prefix('\u{feff}').unwrap_or(&source);
    let mut lines = source.lines();
    if lines.next().map(str::trim_end) != Some(FENCE) {
        return Err(PageError::MissingFrontMatter);
    }
    let mut head = Vec::new();
    let mut closed = false;
    for line in lines.by_ref() {
        if line.trim_end() == FENCE {
            closed = true;
            break;
        }
        head.push(line);
    }
    if !closed {
        return Err(PageError::UnclosedFrontMatter);
    }
    let fields = Fields(front_matter(&head)?);
    let body: Vec<&str> = lines.collect();
    let mut body: Vec<&str> = body;
    while body.last().is_some_and(|line| line.trim().is_empty()) {
        body.pop();
    }
    if body.last().is_some_and(|line| is_see_also(line.trim())) {
        body.pop();
    }
    let body = body.join("\n");
    let linked = links_of_body(source);
    let bad = |field: &'static str, why: String| PageError::BadField { field, reason: why };
    let kind_word = fields.one("kind")?.ok_or(PageError::MissingField("kind"))?;
    let kind = kind_of(kind_word).ok_or_else(|| {
        bad(
            "kind",
            format!("{kind_word:?} is not decision, feature, lesson or repo"),
        )
    })?;
    let confirmed_by = fields
        .one("confirmed-at")?
        .map(|confirmed| {
            CommitId::parse(confirmed).map_err(|why| bad("confirmed-at", why.to_string()))
        })
        .transpose()?;
    let stale = match fields.one("stale")? {
        None | Some("false") => false,
        Some("true") => true,
        Some(other) => return Err(bad("stale", format!("{other:?} is not true or false"))),
    };
    let retired = match fields.one("retired")? {
        None | Some("false") => false,
        Some("true") => true,
        Some(other) => return Err(bad("retired", format!("{other:?} is not true or false"))),
    };
    let text = Prose::parse(&body).map_err(|why| bad("text", why.to_string()))?;
    let linked = linked
        .iter()
        .map(|link| Line::parse(link).map_err(|why| bad("links", why.to_string())))
        .collect::<Result<Vec<_>, _>>()?;
    let mut entry = Entry::read_hand_edited(EntryDraft {
        kind,
        text,
        repos: fields.many("repos", RepoName::parse)?,
        paths: fields.many("paths", Line::parse)?,
        tags: fields.many("tags", Tag::parse)?,
        links: linked,
        confirmed_by,
    })
    .map_err(PageError::Entry)?;
    entry.stale = stale;
    entry.retired = retired;
    Ok(entry)
}

fn links_of_body(source: &str) -> Vec<String> {
    let mut parts = source.splitn(3, FENCE);
    let body = parts.nth(2).unwrap_or_default();
    wikilinks(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::ENTRY_LIMIT;

    fn entry(text: &str, links: &[&str]) -> Entry {
        let mut entry = Entry::write(EntryDraft {
            kind: EntryKind::Decision,
            text: Prose::parse(text).unwrap(),
            repos: vec![
                RepoName::parse("made-by-moonlight/plumage").unwrap(),
                RepoName::parse("made-by-moonlight/infra").unwrap(),
            ],
            paths: vec![
                Line::parse("crates/backend").unwrap(),
                Line::parse("*.md").unwrap(),
            ],
            tags: vec![Tag::parse("auth").unwrap()],
            links: links.iter().map(|l| Line::parse(l).unwrap()).collect(),
            confirmed_by: Some(CommitId::parse(&"a".repeat(40)).unwrap()),
        })
        .unwrap();
        entry.stale = true;
        entry
    }

    #[test]
    fn a_page_reads_as_a_wiki_page() {
        let page = render_page(&entry(
            "Tokens rotate weekly.",
            &["token-store", "rotation"],
        ));
        assert_eq!(
            page,
            "---\nkind: decision\nrepos:\n  - made-by-moonlight/plumage\n  - \
             made-by-moonlight/infra\npaths:\n  - crates/backend\n  - \"*.md\"\ntags:\n  - auth\n\
             confirmed-at: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\nstale: true\n---\n\n\
             Tokens rotate weekly.\n\nSee also: [[token-store]], [[rotation]]\n"
        );
    }

    #[test]
    fn a_rendered_page_reads_back_as_the_same_entry() {
        for original in [
            entry("Tokens rotate weekly.", &["token-store", "rotation"]),
            entry("See [[token-store]] for how.", &["token-store"]),
            entry("No links at all.", &[]),
        ] {
            assert_eq!(parse_page(&render_page(&original)), Ok(original));
        }
    }

    #[test]
    fn a_page_without_a_commit_reads_back_unconfirmed() {
        let mut original = entry("Nothing confirms this yet.", &[]);
        original.confirmed_by = None;
        let page = render_page(&original);
        assert!(!page.contains("confirmed-at"));
        assert_eq!(parse_page(&page), Ok(original));
    }

    #[test]
    fn links_named_in_the_text_are_not_repeated() {
        let page = render_page(&entry("See [[token-store]].", &["token-store"]));
        assert!(!page.contains("See also"));
    }

    #[test]
    fn a_hand_written_page_is_read() {
        let page = format!(
            "---\r\ntitle: Ignored\r\nkind: lesson\r\nrepos: [made-by-moonlight/plumage]\r\n\
             tags: [auth, 'ui']\r\nconfirmed-at: {}\r\n---\r\n\r\nUse [[a|the a page]] and \
             [[b]].\r\n",
            "b".repeat(40)
        );
        let read = parse_page(&page).unwrap();
        assert_eq!(read.kind, EntryKind::Lesson);
        assert_eq!(read.tags.len(), 2);
        assert!(read.paths.is_empty() && !read.stale);
        assert_eq!(
            read.links.iter().map(Line::as_str).collect::<Vec<_>>(),
            ["a", "b"]
        );
    }

    #[test]
    fn an_over_long_hand_edited_page_is_read_and_flagged() {
        let page = render_page(&entry("short", &[])).replace("short", &"x".repeat(ENTRY_LIMIT + 5));
        assert!(parse_page(&page).unwrap().over_limit);
    }

    #[test]
    fn a_retired_page_round_trips() {
        let retired = entry("Old fact.", &[]).retire(CommitId::parse(&"b".repeat(40)).unwrap());
        let page = render_page(&retired);
        assert!(page.contains("retired: true\n"), "{page}");
        assert_eq!(parse_page(&page), Ok(retired));
        let bad = page.replace("retired: true", "retired: maybe");
        assert!(matches!(parse_page(&bad), Err(PageError::BadField { .. })));
    }

    #[test]
    fn broken_pages_say_what_is_wrong() {
        let good = render_page(&entry("short", &[]));
        let cases = [
            ("no front matter", PageError::MissingFrontMatter),
            ("---\nkind: lesson\n", PageError::UnclosedFrontMatter),
            (
                "---\nnonsense\n---\nbody",
                PageError::UnreadableLine("nonsense".to_owned()),
            ),
            (
                &good.replace("kind: decision\n", ""),
                PageError::MissingField("kind"),
            ),
        ];
        for (page, error) in cases {
            assert_eq!(parse_page(page), Err(error));
        }
        for bad in [
            good.replace("decision", "opinion"),
            good.replace("stale: true", "stale: maybe"),
            good.replace(&"a".repeat(40), "abc"),
            good.replace("short", ""),
        ] {
            assert!(matches!(parse_page(&bad), Err(PageError::BadField { .. })));
        }
        let no_repo = "---\nkind: lesson\nrepos: []\nconfirmed-at: ".to_owned()
            + &"a".repeat(40)
            + "\n---\nbody";
        assert_eq!(
            parse_page(&no_repo),
            Err(PageError::Entry(EntryError::NoRepo))
        );
    }
}
