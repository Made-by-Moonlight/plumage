use crate::error::RepoError;
use crate::repo::{Repo, has_extension};
use crate::violation::Violation;

const FIX: &str = "Make the code say it: rename, extract a function, or encode the rule as a type, test or check. Allowed forms: `// SAFETY:` on unsafe code, `// UPSTREAM: https://...` linking the upstream bug you are forced to work around.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Rust,
    Dart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentKind {
    Line,
    Doc,
    Block,
    DocBlock,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Comment {
    pub line: usize,
    pub kind: CommentKind,
    pub body: String,
}

pub fn run(repo: &Repo) -> Result<Vec<Violation>, RepoError> {
    let rules = &repo.rules.comments;
    let mut out = Vec::new();
    for file in &repo.files {
        let language = if has_extension(file, "rs") {
            Language::Rust
        } else if has_extension(file, "dart") {
            Language::Dart
        } else {
            continue;
        };
        if rules
            .skip
            .iter()
            .any(|prefix| file.starts_with(prefix.as_str()))
        {
            continue;
        }
        let docs_allowed = rules
            .doc_comments_allowed_in
            .iter()
            .any(|prefix| file.starts_with(prefix.as_str()));
        for comment in comments(&repo.read(file)?, language) {
            if let Some(problem) = problem(&comment, docs_allowed, &rules.allowed_prefixes) {
                out.push(Violation::new(
                    "comments",
                    format!("{file}:{}", comment.line),
                    problem,
                    FIX,
                ));
            }
        }
    }
    Ok(out)
}

fn problem(comment: &Comment, docs_allowed: bool, allowed_prefixes: &[String]) -> Option<String> {
    match comment.kind {
        CommentKind::Line => {
            if allowed_prefixes
                .iter()
                .any(|prefix| comment.body.starts_with(prefix.as_str()))
            {
                None
            } else {
                Some(format!("comment `{}`", preview(&comment.body)))
            }
        }
        CommentKind::Doc | CommentKind::DocBlock => {
            if docs_allowed {
                None
            } else {
                Some(format!(
                    "doc comment `{}` outside kernel and app crates",
                    preview(&comment.body)
                ))
            }
        }
        CommentKind::Block => Some(format!("block comment `{}`", preview(&comment.body))),
    }
}

fn preview(body: &str) -> String {
    let first_line = body.lines().next().unwrap_or_default();
    let mut preview: String = first_line.chars().take(60).collect();
    if first_line.chars().count() > 60 {
        preview.push('…');
    }
    preview
}

pub fn comments(source: &str, language: Language) -> Vec<Comment> {
    let chars: Vec<char> = source.chars().collect();
    let mut lexer = Lexer {
        src: &chars,
        pos: 0,
        line: 1,
        language,
        comments: Vec::new(),
    };
    lexer.code(false);
    lexer.comments
}

struct Lexer<'a> {
    src: &'a [char],
    pos: usize,
    line: usize,
    language: Language,
    comments: Vec<Comment>,
}

impl Lexer<'_> {
    fn peek(&self, offset: usize) -> Option<char> {
        self.src.get(self.pos + offset).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek(0)?;
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
        }
        Some(c)
    }

    fn bump_n(&mut self, n: usize) {
        for _ in 0..n {
            self.bump();
        }
    }

    fn starts_with(&self, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(offset, c)| self.peek(offset) == Some(c))
    }

    fn code(&mut self, stop_at_unmatched_brace: bool) {
        let mut depth = 0_usize;
        while let Some(c) = self.peek(0) {
            if self.starts_with("//") {
                self.line_comment();
            } else if self.starts_with("/*") {
                self.block_comment();
            } else if c == '{' {
                depth += 1;
                self.bump();
            } else if c == '}' {
                self.bump();
                if depth == 0 && stop_at_unmatched_brace {
                    return;
                }
                depth = depth.saturating_sub(1);
            } else if c == '"' {
                self.quoted(false);
            } else if c == '\'' {
                match self.language {
                    Language::Rust => self.rust_char_or_lifetime(),
                    Language::Dart => self.quoted(false),
                }
            } else if c.is_alphabetic() || c == '_' {
                self.identifier();
            } else {
                self.bump();
            }
        }
    }

    fn identifier(&mut self) {
        let mut name = String::new();
        while let Some(c) = self.peek(0).filter(|c| c.is_alphanumeric() || *c == '_') {
            name.push(c);
            self.bump();
        }
        match self.language {
            Language::Rust if matches!(name.as_str(), "r" | "br" | "cr") => self.rust_raw_string(),
            Language::Dart if name == "r" && matches!(self.peek(0), Some('"' | '\'')) => {
                self.quoted(true);
            }
            Language::Rust | Language::Dart => {}
        }
    }

    fn rust_raw_string(&mut self) {
        let mut hashes = 0;
        while self.peek(hashes) == Some('#') {
            hashes += 1;
        }
        if self.peek(hashes) != Some('"') {
            return;
        }
        self.bump_n(hashes + 1);
        let closing: String = std::iter::once('"')
            .chain(std::iter::repeat_n('#', hashes))
            .collect();
        while self.peek(0).is_some() {
            if self.starts_with(&closing) {
                self.bump_n(closing.chars().count());
                return;
            }
            self.bump();
        }
    }

    fn rust_char_or_lifetime(&mut self) {
        if self.peek(1) == Some('\\') {
            self.bump_n(3);
            while let Some(c) = self.bump() {
                if c == '\'' {
                    return;
                }
            }
        } else if self.peek(2) == Some('\'') {
            self.bump_n(3);
        } else {
            self.bump();
        }
    }

    fn quoted(&mut self, raw: bool) {
        let Some(quote) = self.peek(0) else {
            return;
        };
        let triple = self.language == Language::Dart
            && self.peek(1) == Some(quote)
            && self.peek(2) == Some(quote);
        self.bump_n(if triple { 3 } else { 1 });
        while let Some(c) = self.peek(0) {
            if c == quote
                && (!triple || (self.peek(1) == Some(quote) && self.peek(2) == Some(quote)))
            {
                self.bump_n(if triple { 3 } else { 1 });
                return;
            }
            if !raw && c == '\\' {
                self.bump_n(2);
            } else if !raw && self.language == Language::Dart && self.starts_with("${") {
                self.bump_n(2);
                self.code(true);
            } else {
                self.bump();
            }
        }
    }

    fn line_comment(&mut self) {
        let line = self.line;
        self.bump_n(2);
        let mut body = String::new();
        while let Some(c) = self.peek(0).filter(|c| *c != '\n') {
            body.push(c);
            self.bump();
        }
        let is_doc = (body.starts_with('/') && !body.starts_with("//"))
            || (self.language == Language::Rust && body.starts_with('!'));
        let (kind, body) = if is_doc {
            (CommentKind::Doc, body.get(1..).unwrap_or_default())
        } else {
            (CommentKind::Line, body.as_str())
        };
        self.comments.push(Comment {
            line,
            kind,
            body: body.trim().to_owned(),
        });
    }

    fn block_comment(&mut self) {
        let line = self.line;
        let doc = (self.peek(2) == Some('*') && !matches!(self.peek(3), Some('*' | '/')))
            || (self.language == Language::Rust && self.peek(2) == Some('!'));
        self.bump_n(2);
        let mut depth = 1_usize;
        let mut body = String::new();
        while self.peek(0).is_some() {
            if self.starts_with("/*") {
                depth += 1;
                self.bump_n(2);
            } else if self.starts_with("*/") {
                depth -= 1;
                self.bump_n(2);
                if depth == 0 {
                    break;
                }
            } else if let Some(c) = self.bump() {
                body.push(c);
            }
        }
        self.comments.push(Comment {
            line,
            kind: if doc {
                CommentKind::DocBlock
            } else {
                CommentKind::Block
            },
            body: body.trim_start_matches(['*', '!']).trim().to_owned(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Comment, CommentKind, Language, comments, problem};

    fn kinds(source: &str, language: Language) -> Vec<(usize, CommentKind, String)> {
        comments(source, language)
            .into_iter()
            .map(|Comment { line, kind, body }| (line, kind, body))
            .collect()
    }

    #[test]
    fn finds_rust_line_doc_and_block_comments() {
        let source = "/// doc\nfn a() {} // trailing\n/* block /* nested */ still */\n//! inner\n";
        assert_eq!(
            kinds(source, Language::Rust),
            vec![
                (1, CommentKind::Doc, "doc".to_owned()),
                (2, CommentKind::Line, "trailing".to_owned()),
                (3, CommentKind::Block, "block  nested  still".to_owned()),
                (4, CommentKind::Doc, "inner".to_owned()),
            ]
        );
    }

    #[test]
    fn ignores_comment_markers_inside_rust_strings_chars_and_raw_strings() {
        let source = r##"let a = "// no"; let b = '/'; let c = r#"/* "no" */"#; let d: &'static str = "\"//";"##;
        assert_eq!(comments(source, Language::Rust), Vec::new());
    }

    #[test]
    fn lifetimes_do_not_start_char_literals() {
        let source = "fn f<'a>(x: &'a str) {} // real\n";
        assert_eq!(
            kinds(source, Language::Rust),
            vec![(1, CommentKind::Line, "real".to_owned())]
        );
    }

    #[test]
    fn ignores_markers_in_dart_strings_but_sees_comments_in_interpolation() {
        let source = "final a = 'http://x';\nfinal b = r\"//\";\nfinal c = '''\n// no\n''';\nfinal d = '${f(/* yes */ 1)}';\n";
        assert_eq!(
            kinds(source, Language::Dart),
            vec![(6, CommentKind::Block, "yes".to_owned())]
        );
    }

    #[test]
    fn dart_ignore_directives_are_comments() {
        let source = "// ignore: avoid_print\nprint(1);\n";
        assert_eq!(
            kinds(source, Language::Dart),
            vec![(1, CommentKind::Line, "ignore: avoid_print".to_owned())]
        );
    }

    #[test]
    fn allowed_prefixes_and_doc_locations_pass() {
        let allowed = vec!["SAFETY:".to_owned()];
        let safety = Comment {
            line: 1,
            kind: CommentKind::Line,
            body: "SAFETY: ptr is valid".to_owned(),
        };
        let doc = Comment {
            line: 1,
            kind: CommentKind::Doc,
            body: "A port.".to_owned(),
        };
        let plain = Comment {
            line: 1,
            kind: CommentKind::Line,
            body: "hack".to_owned(),
        };

        assert_eq!(problem(&safety, false, &allowed), None);
        assert_eq!(problem(&doc, true, &allowed), None);
        assert!(problem(&doc, false, &allowed).is_some());
        assert!(problem(&plain, true, &allowed).is_some());
    }
}
