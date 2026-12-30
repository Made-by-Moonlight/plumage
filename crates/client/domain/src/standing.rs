use crate::{Card, CardState};

pub const CONTEXT_LIMIT: usize = 2_000;

const STUCK_AFTER_MS: i64 = 3_600_000;
const FAILED_TRIES_STUCK: u32 = 2;
const NAMED_AT_MOST: usize = 4;
const TITLE_AT_MOST: usize = 50;
const HOW_TO_LOOK_FOR_MORE: &str = "More: `plumage find WORDS` searches the chat, decisions and \
     work of every project, and `recall` searches the brain.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenThread {
    pub title: String,
    pub waits_for_person: bool,
    pub unanswered_for_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardWork {
    pub title: String,
    pub under_way: bool,
    pub waits_for_person: bool,
    pub stuck: bool,
}

impl BoardWork {
    pub fn of(card: &Card) -> Option<Self> {
        let finished = matches!(card.state, CardState::Done { .. }) && card.merge_wait.is_none();
        if card.withdrawn.is_some() || finished {
            return None;
        }
        let failed_often = matches!(
            card.state,
            CardState::Claimed { failed_tries, .. } if failed_tries >= FAILED_TRIES_STUCK
        );
        Some(Self {
            title: card.title.as_str().to_owned(),
            under_way: matches!(card.state, CardState::Claimed { .. }),
            waits_for_person: card.reason_for_person().is_some(),
            stuck: failed_often
                || card.repo_gap.is_some()
                || !card.given_up.is_empty()
                || !card.waits_on_withdrawn.is_empty(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownFact {
    pub name: String,
    pub text: String,
}

pub fn standing_line(threads: &[OpenThread], board: &[BoardWork]) -> String {
    let waiting: Vec<&str> = threads
        .iter()
        .filter(|thread| thread.waits_for_person)
        .map(|thread| thread.title.as_str())
        .chain(
            board
                .iter()
                .filter(|work| work.waits_for_person)
                .map(|work| work.title.as_str()),
        )
        .collect();
    let stuck: Vec<&str> = threads
        .iter()
        .filter(|thread| {
            thread
                .unanswered_for_ms
                .is_some_and(|waited| waited >= STUCK_AFTER_MS)
        })
        .map(|thread| thread.title.as_str())
        .chain(
            board
                .iter()
                .filter(|work| work.stuck)
                .map(|work| work.title.as_str()),
        )
        .collect();
    let under_way = board.iter().filter(|work| work.under_way).count();
    let mut line = format!(
        "How things stand: {} open. {under_way} under way on the board.",
        threads.len()
    );
    line.push_str(&named(" Waiting for the person", &waiting));
    line.push_str(&named(" Stuck", &stuck));
    line
}

fn named(lead: &str, titles: &[&str]) -> String {
    if titles.is_empty() {
        return format!("{lead}: none.");
    }
    let shown: Vec<String> = titles
        .iter()
        .take(NAMED_AT_MOST)
        .map(|title| format!("\"{}\"", clipped(title, TITLE_AT_MOST)))
        .collect();
    let rest = titles.len().saturating_sub(NAMED_AT_MOST);
    if rest == 0 {
        format!("{lead} ({}): {}.", titles.len(), shown.join(", "))
    } else {
        format!(
            "{lead} ({}): {} and {rest} more.",
            titles.len(),
            shown.join(", ")
        )
    }
}

pub fn knowing(facts: &[KnownFact], standing: &str) -> String {
    let tail = format!("\n| {HOW_TO_LOOK_FOR_MORE}");
    let room = CONTEXT_LIMIT
        .saturating_sub(tail.chars().count())
        .saturating_sub(1);
    let mut text = if standing.is_empty() {
        String::new()
    } else {
        clipped(&format!("| {standing}"), room)
    };
    let mut header_added = false;
    for fact in facts {
        let header = if header_added {
            ""
        } else {
            "\n| What is known that fits this message, best match first:"
        };
        let entry = format!("{header}\n| - {}: {}", fact.name, flat(&fact.text));
        if text.chars().count() + entry.chars().count() > room {
            break;
        }
        text.push_str(&entry);
        header_added = true;
    }
    text.push_str(&tail);
    text.trim_start_matches('\n').to_owned()
}

fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn clipped(text: &str, most: usize) -> String {
    let flat = flat(text);
    if flat.chars().count() <= most {
        return flat;
    }
    let keep = most.saturating_sub(1);
    let mut short: String = flat.chars().take(keep).collect();
    short.push('…');
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread(title: &str, waits: bool, unanswered: Option<i64>) -> OpenThread {
        OpenThread {
            title: title.to_owned(),
            waits_for_person: waits,
            unanswered_for_ms: unanswered,
        }
    }

    #[test]
    fn standing_counts_open_names_waiting_and_stuck() {
        let line = standing_line(
            &[
                thread("Login", true, None),
                thread("Billing", false, Some(2 * STUCK_AFTER_MS)),
                thread("Search", false, Some(1_000)),
            ],
            &[],
        );
        assert_eq!(
            line,
            "How things stand: 3 open. 0 under way on the board. Waiting for the person (1): \"Login\". Stuck (1): \"Billing\"."
        );
    }

    #[test]
    fn standing_of_nothing_says_none() {
        assert_eq!(
            standing_line(&[], &[]),
            "How things stand: 0 open. 0 under way on the board. Waiting for the person: none. Stuck: none."
        );
    }

    #[test]
    fn standing_names_few_and_counts_the_rest() {
        let many: Vec<OpenThread> = (0..9)
            .map(|number| thread(&format!("OpenThread {number}"), true, None))
            .collect();
        assert!(standing_line(&many, &[]).contains("(9): \"OpenThread 0\", \"OpenThread 1\", \"OpenThread 2\", \"OpenThread 3\" and 5 more."));
    }

    #[test]
    fn however_much_is_known_the_context_is_at_most_the_limit() {
        let facts: Vec<KnownFact> = (0..500)
            .map(|number| KnownFact {
                name: format!("fact-{number}"),
                text: "ü".repeat(300),
            })
            .collect();
        let threads: Vec<OpenThread> = (0..500)
            .map(|number| thread(&"x".repeat(400 + number), true, Some(STUCK_AFTER_MS)))
            .collect();
        let text = knowing(&facts, &standing_line(&threads, &[]));
        assert!(text.chars().count() <= CONTEXT_LIMIT);
        assert!(text.ends_with(HOW_TO_LOOK_FOR_MORE));
        assert!(text.lines().all(|line| line.starts_with("| ")));
        assert!(text.contains("| - fact-0:"));
    }

    #[test]
    fn what_does_not_fit_is_left_out_with_the_best_match_first() {
        let facts = vec![
            KnownFact {
                name: "first".to_owned(),
                text: "a".repeat(800),
            },
            KnownFact {
                name: "second".to_owned(),
                text: "b".repeat(800),
            },
            KnownFact {
                name: "third".to_owned(),
                text: "c".repeat(800),
            },
        ];
        let text = knowing(&facts, "How things stand: 1 open.");
        assert!(text.contains("| - first:"));
        assert!(text.contains("| - second:"));
        assert!(!text.contains("| - third:"));
        assert!(text.chars().count() <= CONTEXT_LIMIT);
    }

    #[test]
    fn a_small_context_keeps_every_fact() {
        let facts = vec![KnownFact {
            name: "likes-short-answers".to_owned(),
            text: "The person wants short answers.".to_owned(),
        }];
        let text = knowing(&facts, "How things stand: 1 open.");
        assert_eq!(
            text,
            format!(
                "| How things stand: 1 open.\n| What is known that fits this message, best match \
                 first:\n| - likes-short-answers: The person wants short answers.\n| {HOW_TO_LOOK_FOR_MORE}"
            )
        );
    }

    #[test]
    fn standing_counts_the_board_work_under_way_waiting_and_stuck() {
        let work = |title: &str, under_way, waits_for_person, stuck| BoardWork {
            title: title.to_owned(),
            under_way,
            waits_for_person,
            stuck,
        };
        let line = standing_line(
            &[],
            &[
                work("Search", true, false, false),
                work("Billing", false, true, false),
                work("Export", false, false, true),
            ],
        );
        assert_eq!(
            line,
            "How things stand: 0 open. 1 under way on the board. Waiting for the person (1): \
             \"Billing\". Stuck (1): \"Export\"."
        );
    }
}
