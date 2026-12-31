use plumage_client_domain::{LogExcerpt, excerpt_of};

const STAMP: &str = "0000-00-00T00:00:00.000000Z 00O ";

pub fn tail(trace: &str) -> Vec<String> {
    excerpt_of(&lines(trace), |_line| false).end
}

pub fn excerpt(trace: &str) -> LogExcerpt {
    excerpt_of(&lines(trace), is_error)
}

fn lines(trace: &str) -> Vec<String> {
    trace.split('\n').filter_map(cleaned).collect()
}

fn is_error(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.starts_with("error") || lower.contains("error:") || lower.contains("fatal:")
}

fn cleaned(raw: &str) -> Option<String> {
    let line = without_colours(without_stamp(raw));
    let line = line.trim_end_matches('\r');
    let shown = line.rsplit('\r').next().unwrap_or(line);
    let is_marker = line.starts_with("section_start:") || line.starts_with("section_end:");
    if shown.is_empty() || (is_marker && shown.len() == line.len()) {
        None
    } else {
        Some(shown.to_owned())
    }
}

fn without_stamp(line: &str) -> &str {
    let stamped = line.len() >= STAMP.len()
        && line
            .bytes()
            .zip(STAMP.bytes())
            .enumerate()
            .all(|(at, (is, shape))| match (at, shape) {
                (28..=29, _) => is.is_ascii_hexdigit(),
                (30, _) => matches!(is, b'O' | b'E'),
                (31, _) => matches!(is, b' ' | b'+'),
                (_, b'0') => is.is_ascii_digit(),
                (_, shape) => is == shape,
            });
    if stamped {
        line.get(STAMP.len()..).unwrap_or(line)
    } else {
        line
    }
}

fn without_colours(line: &str) -> String {
    let mut kept = String::new();
    let mut letters = line.chars().peekable();
    while let Some(letter) = letters.next() {
        if letter == '\u{1b}' && letters.next_if_eq(&'[').is_some() {
            for part in letters.by_ref() {
                if ('@'..='~').contains(&part) {
                    break;
                }
            }
        } else {
            kept.push(letter);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::tail;

    #[test]
    fn the_end_of_a_log_reads_as_a_person_sees_it() {
        let trace = "2026-12-24T04:24:56.977009Z 01O error: \u{1b}[31;1mtest failed\u{1b}[0;m\n\
                     2026-12-24T04:24:58.365295Z 00O section_end:1798086298:step_script\r\u{1b}[0K\n\
                     2026-12-24T04:24:58.366392Z 00O+section_start:1798086298:cleanup\r\u{1b}[0KCleaning up\n\
                     50%\r100%\r\n\
                     ERROR: Job failed: exit code 1\n";
        assert_eq!(
            tail(trace),
            [
                "error: test failed",
                "Cleaning up",
                "100%",
                "ERROR: Job failed: exit code 1"
            ]
        );
    }

    #[test]
    fn only_the_last_lines_are_kept() {
        let long = (0..200)
            .map(|at| format!("line {at}"))
            .collect::<Vec<_>>()
            .join("\n");
        let kept = tail(&long);
        assert_eq!(kept.len(), 60);
        assert_eq!(kept.last().map(String::as_str), Some("line 199"));
    }
}
