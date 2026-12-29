use crate::{ChatImage, Line, PlumeName, ProjectId, Prose, UnixMillis};

/// Why a page cannot be kept as a design.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DesignError {
    #[error("it is empty")]
    Empty,
    #[error("it is larger than {max} bytes")]
    TooLarge { max: usize },
    #[error("a reply can hold at most {max} designs")]
    TooMany { max: usize },
    #[error("it runs a script ({found}); a design cannot")]
    Script { found: String },
    #[error("it loads from outside the page ({found}); a design must hold everything itself")]
    Network { found: String },
}

/// A self-contained HTML page a designer draws: it has no script and loads nothing from outside
/// itself, so it looks the same on every machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Design {
    pub name: Line,
    pub html: String,
}

impl Design {
    pub const MAX_BYTES: usize = 1024 * 1024;
    pub const MAX_PER_REPLY: usize = 8;

    /// Keeps the page under `name`, if it is one that can be kept.
    pub fn parse(name: &Line, html: &str) -> Result<Self, DesignError> {
        if html.trim().is_empty() {
            return Err(DesignError::Empty);
        }
        if html.len() > Self::MAX_BYTES {
            return Err(DesignError::TooLarge {
                max: Self::MAX_BYTES,
            });
        }
        if let Some(refused) = scan(html) {
            return Err(refused);
        }
        Ok(Self {
            name: name.clone(),
            html: html.to_owned(),
        })
    }

    /// The designs of one reply, or why they cannot all be kept.
    pub fn all(designs: Vec<Self>) -> Result<Vec<Self>, DesignError> {
        if designs.len() > Self::MAX_PER_REPLY {
            return Err(DesignError::TooMany {
                max: Self::MAX_PER_REPLY,
            });
        }
        Ok(designs)
    }
}

/// Which version of a named design a reply made, and when. The first version is 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignVersion {
    pub name: Line,
    pub version: u32,
    pub by: PlumeName,
    pub at: UnixMillis,
}

/// A version of a design with its page, exactly as it was drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptDesign {
    pub version: DesignVersion,
    pub html: String,
}

/// A person's sign-off of one version of a design, by saying so in the chat or one click. Each
/// design has at most one: signing off or picking another version takes the place of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignOff {
    pub name: Line,
    pub version: u32,
    pub by: PlumeName,
    pub at: UnixMillis,
}

/// The design of a project that an item waits for: the item is not offered to a plume until a
/// version of it is signed off.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DesignWait {
    pub project: ProjectId,
    pub name: Line,
}

/// Why one version of a design has no picture, and where its full page is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewFailure {
    pub reason: Prose,
    pub link: Prose,
}

impl PreviewFailure {
    /// The failure to draw `version` of the design `name` of `project`, for `reason`.
    pub fn new(project: &ProjectId, name: &Line, version: u32, reason: &str) -> Self {
        Self {
            reason: Prose::lossy(reason),
            link: Prose::lossy(&format!("plumage:design/{project}/{version}/{name}")),
        }
    }
}

/// What the roost made of one version of a design: its picture, or why there is none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preview {
    Picture(ChatImage),
    Failed(PreviewFailure),
}

/// The preview of one version of a design.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignPreview {
    pub name: Line,
    pub version: u32,
    pub preview: Preview,
}

/// A version of a design that has a preview, whichever kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Previewed {
    pub name: Line,
    pub version: u32,
}

const LOADING: [&str; 10] = [
    "src",
    "srcset",
    "poster",
    "data",
    "action",
    "formaction",
    "background",
    "ping",
    "xlink:href",
    "href",
];

const EMBEDDING: [&str; 6] = ["iframe", "frame", "frameset", "embed", "object", "applet"];

fn scan(html: &str) -> Option<DesignError> {
    let lower = html.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(open) = rest.find('<') {
        rest = &rest[open..];
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.find("-->").map_or("", |end| &after[end + 3..]);
            continue;
        }
        let body = &rest[1..];
        if !body.starts_with(|first: char| first.is_ascii_alphabetic()) {
            rest = body;
            continue;
        }
        let (tag, attributes, after) = read_tag(body);
        if let Some(refused) = refuse_tag(&tag, &attributes) {
            return Some(refused);
        }
        rest = after;
        if tag == "style" {
            let end = rest.find("</style").unwrap_or(rest.len());
            if let Some(refused) = refuse_style(&rest[..end]) {
                return Some(refused);
            }
            rest = &rest[end..];
        }
    }
    None
}

fn read_tag(body: &str) -> (String, Vec<(String, String)>, &str) {
    let name_end = body
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == ':'))
        .unwrap_or(body.len());
    let tag = body[..name_end].to_owned();
    let mut rest = &body[name_end..];
    let mut attributes = Vec::new();
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        let Some(first) = rest.chars().next() else {
            return (tag, attributes, "");
        };
        if first == '>' {
            return (tag, attributes, &rest[1..]);
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '=' || c == '>' || c == '/')
            .unwrap_or(rest.len())
            .max(first.len_utf8());
        let name = rest[..end].to_owned();
        rest = rest[end..].trim_start();
        let mut value = String::new();
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let (read, left) = read_value(after);
            value = read;
            rest = left;
        }
        attributes.push((name, value));
    }
}

fn read_value(text: &str) -> (String, &str) {
    if let Some(quote @ ('"' | '\'')) = text.chars().next() {
        let inside = &text[1..];
        return match inside.find(quote) {
            Some(end) => (inside[..end].to_owned(), &inside[end + 1..]),
            None => (inside.to_owned(), ""),
        };
    }
    let end = text
        .find(|c: char| c.is_whitespace() || c == '>')
        .unwrap_or(text.len());
    (text[..end].to_owned(), &text[end..])
}

fn refuse_tag(tag: &str, attributes: &[(String, String)]) -> Option<DesignError> {
    if tag == "script" {
        return Some(script("a <script> element"));
    }
    if EMBEDDING.contains(&tag) || tag == "base" {
        return Some(network(&format!("a <{tag}> element")));
    }
    for (name, value) in attributes {
        let plain: String = value.chars().filter(|c| !c.is_whitespace()).collect();
        if name.len() > 2 && name.starts_with("on") {
            return Some(script(&format!("the {name} attribute")));
        }
        if plain.starts_with("javascript:") || plain.starts_with("vbscript:") {
            return Some(script(&format!("a script address in {name}")));
        }
        if name == "style"
            && let Some(refused) = refuse_style(value)
        {
            return Some(refused);
        }
        if tag == "meta" && name == "http-equiv" && plain == "refresh" {
            return Some(network("a page refresh"));
        }
        let link = tag == "a" || tag == "area";
        if LOADING.contains(&name.as_str()) && !(link && name == "href") && outside(&plain) {
            return Some(network(&format!("{name}=\"{}\"", shorten(value))));
        }
    }
    None
}

fn outside(address: &str) -> bool {
    !(address.is_empty() || address.starts_with("data:") || address.starts_with('#'))
}

fn refuse_style(css: &str) -> Option<DesignError> {
    if css.contains("@import") {
        return Some(network("a CSS @import"));
    }
    let mut rest = css;
    while let Some(open) = rest.find("url(") {
        let after = &rest[open + 4..];
        let end = after.find(')').unwrap_or(after.len());
        let address: String = after[..end]
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '"' && *c != '\'')
            .collect();
        if outside(&address) {
            return Some(network(&format!("url({})", shorten(&address))));
        }
        rest = &after[end..];
    }
    None
}

fn shorten(text: &str) -> String {
    text.chars().take(40).collect()
}

fn script(found: &str) -> DesignError {
    DesignError::Script {
        found: found.to_owned(),
    }
}

fn network(found: &str) -> DesignError {
    DesignError::Network {
        found: found.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name() -> Line {
        Line::parse("login").unwrap()
    }

    fn refused(html: &str) -> DesignError {
        Design::parse(&name(), html).unwrap_err()
    }

    #[test]
    fn keeps_a_page_that_holds_everything() {
        let html = "<!doctype html><html><head><style>body{background:url(data:image/png;base64,AA)}\
                    </style></head><body><a href=\"https://example.com\">x</a>\
                    <img src=\"data:image/png;base64,AA\"><svg><use href=\"#a\"/></svg></body></html>";
        let design = Design::parse(&name(), html).unwrap();
        assert_eq!(design.html, html);
        assert_eq!(design.name, name());
    }

    #[test]
    fn refuses_nothing_in_a_comment() {
        assert!(Design::parse(&name(), "<!-- <script>x</script> --><p>hi</p> a < b").is_ok());
    }

    #[test]
    fn refuses_an_empty_page() {
        assert_eq!(refused("  \n"), DesignError::Empty);
    }

    #[test]
    fn refuses_a_page_that_is_too_large() {
        let html = format!("<p>{}</p>", "a".repeat(Design::MAX_BYTES));
        assert_eq!(
            refused(&html),
            DesignError::TooLarge {
                max: Design::MAX_BYTES
            }
        );
    }

    #[test]
    fn refuses_too_many_designs_in_one_reply() {
        let one = Design::parse(&name(), "<p>a</p>").unwrap();
        assert_eq!(
            Design::all(vec![one; Design::MAX_PER_REPLY + 1]),
            Err(DesignError::TooMany {
                max: Design::MAX_PER_REPLY
            })
        );
    }

    #[test]
    fn refuses_scripts_however_they_are_written() {
        for html in [
            "<SCRIPT>go()</SCRIPT>",
            "<p onclick=\"go()\">x</p>",
            "<a href=\" java\nscript:go()\">x</a>",
            "<p>ok</p><script src=x>",
        ] {
            assert!(
                matches!(refused(html), DesignError::Script { .. }),
                "{html}"
            );
        }
    }

    #[test]
    fn refuses_what_loads_from_the_network() {
        for html in [
            "<img src=\"https://example.com/a.png\">",
            "<img src='//example.com/a.png'>",
            "<link rel=stylesheet href=\"style.css\">",
            "<style>@import 'a.css';</style>",
            "<style>p{background:url( \"http://a/b\" )}</style>",
            "<p style=\"background:url(b.png)\">x</p>",
            "<iframe srcdoc=\"x\"></iframe>",
            "<meta http-equiv=\"refresh\" content=\"0;url=x\">",
            "<form action=\"/send\"></form>",
        ] {
            assert!(
                matches!(refused(html), DesignError::Network { .. }),
                "{html}"
            );
        }
    }

    #[test]
    fn says_why_in_words() {
        assert_eq!(
            refused("<script>").to_string(),
            "it runs a script (a <script> element); a design cannot"
        );
    }

    #[test]
    fn a_failed_preview_names_the_reason_and_links_the_full_page() {
        let project = ProjectId::parse("shop").unwrap();
        let failure = PreviewFailure::new(&project, &name(), 3, "no browser\u{7} found");
        assert_eq!(failure.reason.as_str(), "no browser  found");
        assert_eq!(failure.link.as_str(), "plumage:design/shop/3/login");
    }

    #[test]
    fn a_failed_preview_with_no_reason_still_says_something() {
        let project = ProjectId::parse("shop").unwrap();
        let failure = PreviewFailure::new(&project, &name(), 1, "  ");
        assert_eq!(failure.reason.as_str(), "(nothing was said)");
    }
}
