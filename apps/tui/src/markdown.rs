use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

const COLUMN_GAP: &str = "  ";

pub fn plain(markdown: &str) -> String {
    let mut writer = Writer::default();
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    for event in Parser::new_ext(markdown, options) {
        writer.event(event);
    }
    writer.finish()
}

#[derive(Default)]
struct Table {
    rows: Vec<Vec<String>>,
    cell: String,
}

#[derive(Default)]
struct Writer {
    lines: Vec<String>,
    line: String,
    lists: Vec<Option<u64>>,
    quotes: usize,
    item_open: bool,
    code: bool,
    table: Option<Table>,
    links: Vec<(String, usize)>,
    heading_from: Option<usize>,
}

impl Writer {
    fn quoted(&self) -> String {
        "│ ".repeat(self.quotes)
    }

    fn continuation(&self) -> String {
        format!("{}{}", self.quoted(), "  ".repeat(self.lists.len()))
    }

    fn target(&mut self) -> &mut String {
        match &mut self.table {
            Some(table) => &mut table.cell,
            None => &mut self.line,
        }
    }

    fn begin(&mut self) {
        self.item_open = false;
        if self.table.is_none() && self.line.is_empty() {
            self.line = self.continuation();
        }
    }

    fn write(&mut self, text: &str) {
        self.begin();
        self.target().push_str(text);
    }

    fn flush(&mut self) {
        let line = std::mem::take(&mut self.line);
        if !line.trim().is_empty() {
            self.lines.push(line.trim_end().to_owned());
        }
    }

    fn gap(&mut self) {
        self.flush();
        if self
            .lines
            .last()
            .is_some_and(|last| !last.trim().is_empty())
        {
            self.lines.push(self.quoted().trim_end().to_owned());
        }
    }

    fn block(&mut self) {
        if self.item_open {
            self.item_open = false;
        } else {
            self.gap();
        }
    }

    fn code_lines(&mut self, text: &str) {
        let indent = format!("{}    ", self.continuation());
        for line in text.lines() {
            self.lines
                .push(format!("{indent}{line}").trim_end().to_owned());
        }
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) if self.code => self.code_lines(&text),
            Event::Text(text)
            | Event::Code(text)
            | Event::InlineMath(text)
            | Event::DisplayMath(text)
            | Event::InlineHtml(text) => self.write(&text),
            Event::Html(text) => {
                for line in text.lines() {
                    self.write(line);
                    self.flush();
                }
            }
            Event::FootnoteReference(name) => self.write(&format!("[{name}]")),
            Event::SoftBreak | Event::HardBreak => match &mut self.table {
                Some(table) => table.cell.push(' '),
                None => self.flush(),
            },
            Event::Rule => {
                self.gap();
                let rule = format!("{}────────", self.continuation());
                self.lines.push(rule);
            }
            Event::TaskListMarker(done) => self.write(if done { "[x] " } else { "[ ] " }),
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph
            | Tag::HtmlBlock
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::FootnoteDefinition(_)
            | Tag::MetadataBlock(_) => self.block(),
            Tag::Heading { .. } => {
                self.block();
                self.begin();
                self.heading_from = Some(self.line.chars().count());
            }
            Tag::BlockQuote(_) => {
                self.block();
                self.quotes += 1;
            }
            Tag::CodeBlock(_) => {
                self.block();
                self.code = true;
            }
            Tag::List(first) => {
                if self.lists.is_empty() {
                    self.block();
                } else {
                    self.flush();
                }
                self.lists.push(first);
            }
            Tag::Item => self.item(),
            Tag::Table(_) => {
                self.block();
                self.table = Some(Table::default());
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(table) = &mut self.table {
                    table.rows.push(Vec::new());
                }
            }
            Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => {
                self.begin();
                let from = self.target().len();
                self.links.push((dest_url.to_string(), from));
            }
            Tag::TableCell
            | Tag::Emphasis
            | Tag::Strong
            | Tag::Strikethrough
            | Tag::Superscript
            | Tag::Subscript => {}
        }
    }

    fn item(&mut self) {
        self.flush();
        let marker = match self.lists.last_mut() {
            Some(Some(number)) => {
                let marker = format!("{number}. ");
                *number += 1;
                marker
            }
            Some(None) | None => "• ".to_owned(),
        };
        let depth = self.lists.len().saturating_sub(1);
        self.line = format!("{}{}{marker}", self.quoted(), "  ".repeat(depth));
        self.item_open = true;
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph
            | TagEnd::HtmlBlock
            | TagEnd::Item
            | TagEnd::DefinitionListTitle
            | TagEnd::DefinitionListDefinition
            | TagEnd::FootnoteDefinition
            | TagEnd::DefinitionList
            | TagEnd::MetadataBlock(_) => self.flush(),
            TagEnd::Heading(_) => self.underline(),
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quotes = self.quotes.saturating_sub(1);
            }
            TagEnd::CodeBlock => self.code = false,
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::Table => self.table_lines(),
            TagEnd::TableCell => {
                if let Some(table) = &mut self.table {
                    let cell = std::mem::take(&mut table.cell);
                    if let Some(row) = table.rows.last_mut() {
                        row.push(cell.trim().to_owned());
                    }
                }
            }
            TagEnd::Link | TagEnd::Image => self.link_end(),
            TagEnd::TableHead
            | TagEnd::TableRow
            | TagEnd::Emphasis
            | TagEnd::Strong
            | TagEnd::Strikethrough
            | TagEnd::Superscript
            | TagEnd::Subscript => {}
        }
    }

    fn underline(&mut self) {
        let from = self.heading_from.take().unwrap_or_default();
        let width = self.line.chars().count().saturating_sub(from);
        let indent: String = self.line.chars().take(from).collect();
        self.flush();
        if width > 0 {
            self.lines.push(format!("{indent}{}", "─".repeat(width)));
        }
    }

    fn link_end(&mut self) {
        let Some((dest, from)) = self.links.pop() else {
            return;
        };
        let target = self.target();
        let shown = target.get(from..).unwrap_or_default().to_owned();
        if !dest.is_empty() && shown != dest && !dest.starts_with('#') {
            if shown.is_empty() {
                target.push_str(&dest);
            } else {
                target.push_str(" (");
                target.push_str(&dest);
                target.push(')');
            }
        }
    }

    fn table_lines(&mut self) {
        let Some(table) = self.table.take() else {
            return;
        };
        let columns = table.rows.iter().map(Vec::len).max().unwrap_or_default();
        let widths: Vec<usize> = (0..columns)
            .map(|column| {
                let width = |row: &Vec<String>| row.get(column).map_or(0, |c| c.chars().count());
                table.rows.iter().map(width).max().unwrap_or_default()
            })
            .collect();
        let indent = self.continuation();
        let line = |cells: Vec<String>| {
            format!("{indent}{}", cells.join(COLUMN_GAP))
                .trim_end()
                .to_owned()
        };
        let pad = |row: &Vec<String>| {
            let padded = widths.iter().enumerate().map(|(column, width)| {
                let cell = row.get(column).map_or("", String::as_str);
                format!("{cell:<width$}")
            });
            line(padded.collect())
        };
        let mut rows = table.rows.iter();
        if let Some(head) = rows.next() {
            self.lines.push(pad(head));
            self.lines.push(line(
                widths.iter().map(|width| "─".repeat(*width)).collect(),
            ));
        }
        for row in rows {
            self.lines.push(pad(row));
        }
    }

    fn finish(mut self) -> String {
        self.flush();
        while self.lines.last().is_some_and(|last| last.trim().is_empty()) {
            self.lines.pop();
        }
        self.lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn draws_a_table_as_aligned_columns() {
        let table = "Pick one:\n\n| Option | Leads to |\n|---|---|\n| **A** | A token a day |\n| B | `never` |\n";
        insta::assert_snapshot!(plain(table));
    }

    #[test]
    fn shows_lists_headings_code_and_links_without_their_markers() {
        let reply = "## Folding #158 in\n\nI propose **two** steps:\n\n1. Rotate *daily*\n   - keep `token.rs`\n   - drop the cron\n2. Ship it\n\n```\nlet a = 1;\n```\n\nSee [the issue](https://example.com/158) or <https://example.com>.\n\n> Quoted\n\n<b>raw</b> html";
        insta::assert_snapshot!(plain(reply));
    }

    #[test]
    fn keeps_plain_text_as_it_is() {
        assert_eq!(
            plain("How long should a token live?\nA day seems enough."),
            "How long should a token live?\nA day seems enough."
        );
    }
}
