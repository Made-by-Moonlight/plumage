const LINES_BEFORE_ERROR: usize = 10;
const LINES_IN_ALL: usize = 60;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogExcerpt {
    pub around_error: Vec<String>,
    pub end: Vec<String>,
}

pub fn excerpt_of(lines: &[String], is_error: impl Fn(&str) -> bool) -> LogExcerpt {
    let first_error = lines.iter().position(|line| is_error(line));
    let (around_error, after) = match first_error {
        Some(at) => {
            let from = at.saturating_sub(LINES_BEFORE_ERROR);
            let around = lines.iter().skip(from).take(at + 1 - from).cloned();
            (around.collect(), at + 1)
        }
        None => (Vec::new(), 0),
    };
    let room = LINES_IN_ALL.saturating_sub(around_error.len());
    let from = after.max(lines.len().saturating_sub(room));
    LogExcerpt {
        around_error,
        end: lines.iter().skip(from).cloned().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(count: usize) -> Vec<String> {
        (0..count).map(|n| format!("line {n}")).collect()
    }

    fn is_error(line: &str) -> bool {
        line.contains("ERR")
    }

    #[test]
    fn an_error_far_from_the_end_is_kept_with_what_came_before_it() {
        let mut lines = numbered(30);
        lines.push("ERR boom".to_owned());
        lines.extend((0..100).map(|n| format!("cleanup {n}")));

        let excerpt = excerpt_of(&lines, is_error);

        assert_eq!(excerpt.around_error.len(), 11);
        assert_eq!(excerpt.around_error.first().unwrap(), "line 20");
        assert_eq!(excerpt.around_error.last().unwrap(), "ERR boom");
        assert_eq!(excerpt.end.len(), 49);
        assert_eq!(excerpt.end.last().unwrap(), "cleanup 99");
    }

    #[test]
    fn the_end_does_not_repeat_lines_after_a_near_error() {
        let mut lines = numbered(3);
        lines.push("ERR boom".to_owned());
        lines.push("after".to_owned());

        let excerpt = excerpt_of(&lines, is_error);

        assert_eq!(excerpt.around_error.len(), 4);
        assert_eq!(excerpt.end, ["after"]);
    }

    #[test]
    fn a_log_without_an_error_gives_its_end() {
        let excerpt = excerpt_of(&numbered(100), is_error);

        assert_eq!(excerpt.around_error, Vec::<String>::new());
        assert_eq!(excerpt.end.len(), 60);
        assert_eq!(excerpt.end.last().unwrap(), "line 99");
    }
}
