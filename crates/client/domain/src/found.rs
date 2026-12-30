use plumage_kernel::UnixMillis;

use crate::clipped;

pub const MOST_FOUND_LINES: usize = 10;
const LINE_TEXT_AT_MOST: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    Message,
    Decision,
    Work,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Searchable {
    pub project: String,
    pub work: String,
    pub label: String,
    pub said: Said,
    pub by: String,
    pub text: String,
    pub at: UnixMillis,
}

pub fn find_lines(words: &[String], everything: &[Searchable]) -> Vec<String> {
    let wanted: Vec<String> = words
        .iter()
        .flat_map(|word| word.split_whitespace())
        .map(str::to_lowercase)
        .collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut matching: Vec<&Searchable> = everything
        .iter()
        .filter(|one| {
            let haystack = format!("{} {}", one.label, one.text).to_lowercase();
            wanted.iter().all(|word| haystack.contains(word))
        })
        .collect();
    matching.sort_by_key(|one| std::cmp::Reverse(one.at));
    matching
        .into_iter()
        .take(MOST_FOUND_LINES)
        .map(line_of)
        .collect()
}

fn line_of(one: &Searchable) -> String {
    let kind = match one.said {
        Said::Message => "message",
        Said::Decision => "decision",
        Said::Work => "work",
    };
    let who = if one.by.is_empty() {
        String::new()
    } else {
        format!(" {}", one.by)
    };
    format!(
        "{}/{} {kind}{who}: {}",
        one.project,
        one.work,
        clipped(&one.text, LINE_TEXT_AT_MOST)
    )
}

pub fn read_in_full_hint(lines: &[String]) -> Option<&'static str> {
    if lines.is_empty() {
        None
    } else {
        Some(
            "Read one in full: `plumage project PROJECT --work WORK`, with PROJECT and WORK from the start of its line, written project/work.",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(work: &str, said: Said, text: &str, at: i64) -> Searchable {
        Searchable {
            project: "shop".to_owned(),
            work: work.to_owned(),
            label: format!("Label of {work}"),
            said,
            by: "ana".to_owned(),
            text: text.to_owned(),
            at: UnixMillis::new(at),
        }
    }

    #[test]
    fn every_word_must_match_whatever_the_case() {
        let everything = vec![
            one("a", Said::Message, "Prefer SHORT answers", 1),
            one("b", Said::Message, "Prefer long answers", 2),
        ];
        let lines = find_lines(&["short".to_owned(), "PREFER".to_owned()], &everything);
        assert_eq!(
            lines,
            vec!["shop/a message ana: Prefer SHORT answers".to_owned()]
        );
    }

    #[test]
    fn at_most_ten_lines_newest_first_each_clipped() {
        let everything: Vec<Searchable> = (0..30)
            .map(|number| {
                one(
                    &format!("w{number}"),
                    Said::Decision,
                    &"word ".repeat(100),
                    number,
                )
            })
            .collect();
        let lines = find_lines(&["word".to_owned()], &everything);
        assert_eq!(lines.len(), MOST_FOUND_LINES);
        assert!(lines[0].starts_with("shop/w29 decision"));
        assert!(lines.iter().all(|line| line.chars().count() < 160));
    }

    #[test]
    fn work_labels_are_searched_too() {
        let everything = vec![one("a", Said::Work, "Billing", 0)];
        let lines = find_lines(&["label".to_owned()], &everything);
        assert_eq!(lines, vec!["shop/a work ana: Billing".to_owned()]);
    }

    #[test]
    fn no_words_find_nothing_and_nothing_found_needs_no_hint() {
        let everything = vec![one("a", Said::Message, "text", 0)];
        assert_eq!(find_lines(&[], &everything), Vec::<String>::new());
        assert_eq!(read_in_full_hint(&[]), None);
        assert!(read_in_full_hint(&["line".to_owned()]).is_some());
    }
}
