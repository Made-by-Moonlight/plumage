use plumage_kernel::{AerieAct, AerieKind, AerieSwitches, UnixMillis};

use crate::age_label;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AerieRow {
    pub kind: AerieKind,
    pub when: String,
    pub woken_by: String,
    pub did: String,
    pub why: String,
}

impl AerieRow {
    pub fn line(&self) -> String {
        format!(
            "{} ago | {} | woken by: {} | did: {} | why: {}",
            self.when,
            self.kind.title(),
            self.woken_by,
            self.did,
            self.why
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AerieSwitch {
    pub kind: AerieKind,
    pub allowed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AerieView {
    pub rows: Vec<AerieRow>,
    pub switches: Vec<AerieSwitch>,
}

impl AerieView {
    pub fn of(switches: &AerieSwitches, acts: &[AerieAct], now: UnixMillis) -> Self {
        Self {
            rows: acts
                .iter()
                .map(|act| AerieRow {
                    kind: act.kind,
                    when: age_label(now, act.at),
                    woken_by: act.woken_by.as_str().to_owned(),
                    did: act.did.as_str().to_owned(),
                    why: act.why.as_str().to_owned(),
                })
                .collect(),
            switches: AerieKind::ALL
                .into_iter()
                .map(|kind| AerieSwitch {
                    kind,
                    allowed: switches.allows(kind),
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::{AerieAct, AerieKind, AerieSwitches, Line, UnixMillis};

    use super::AerieView;

    fn act(kind: AerieKind, at: i64) -> AerieAct {
        AerieAct {
            kind,
            at: UnixMillis::new(at),
            woken_by: Line::parse("kite asked about tokens").unwrap(),
            did: Line::parse("answered: an hour").unwrap(),
            why: Line::parse("the spec says so").unwrap(),
        }
    }

    #[test]
    fn each_act_is_one_line_with_its_cause_deed_and_reason() {
        let view = AerieView::of(
            &AerieSwitches::default(),
            &[act(AerieKind::AnswerQuestions, 0)],
            UnixMillis::new(120_000),
        );
        assert_eq!(
            view.rows[0].line(),
            "2 min ago | Answer questions | woken by: kite asked about tokens | \
             did: answered: an hour | why: the spec says so"
        );
    }

    #[test]
    fn every_kind_has_a_switch_and_the_ones_turned_off_are_not_allowed() {
        let switches = AerieSwitches::default().with(AerieKind::PutFixesOnBoard, false);
        let view = AerieView::of(&switches, &[], UnixMillis::new(0));
        assert_eq!(view.switches.len(), AerieKind::ALL.len());
        let allowed: Vec<(AerieKind, bool)> = view
            .switches
            .iter()
            .map(|switch| (switch.kind, switch.allowed))
            .collect();
        assert_eq!(
            allowed,
            vec![
                (AerieKind::AnswerQuestions, true),
                (AerieKind::GetStuckWorkGoing, true),
                (AerieKind::PutFixesOnBoard, false),
            ]
        );
    }
}
