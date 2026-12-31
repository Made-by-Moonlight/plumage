use plumage_client_app::{
    EventKind, FeatureEvent, FeatureLine, FeaturePage, FeaturePageActions, LeftOut,
    LoadFeatureError,
};
use plumage_kernel::ItemName;

use super::pieces::{PieceTickDto, tick_dto};
use super::under_way::{StretchDto, kind_dto};
use super::{BoardClient, runtime};

pub enum FeaturePageProblem {
    RuntimeUnavailable,
    ServerUnreachable,
    BoardUnavailable,
    ServerMisbehaved,
    NoSuchFeature,
}

pub struct FeaturePageFailure {
    pub problem: FeaturePageProblem,
}

#[derive(Clone, Copy)]
pub enum EventKindDto {
    Agreed,
    FailedCheck,
    Question,
    Merged,
}

pub struct EventChoiceDto {
    pub text: String,
    pub chosen: bool,
}

pub struct EventAnswerDto {
    pub by: String,
    pub text: String,
    pub by_agent: bool,
}

pub struct FeatureEventDto {
    pub number: u32,
    pub kind: EventKindDto,
    pub place: u32,
    pub title: String,
    pub when: String,
    pub body: String,
    pub choices: Vec<EventChoiceDto>,
    pub answer: Option<EventAnswerDto>,
    pub did: String,
}

pub struct FeatureLineDto {
    pub first: String,
    pub now: String,
    pub was: Option<String>,
    pub flag: Option<String>,
    pub agreed_at_start: bool,
    pub added_by: Option<u32>,
    pub changed_by: Option<u32>,
    pub caused_by: Vec<u32>,
}

pub struct LeftOutDto {
    pub text: String,
    pub decided_in: Option<u32>,
}

pub struct FeaturePageDto {
    pub name: String,
    pub title: String,
    pub project: Option<String>,
    pub what: Option<String>,
    pub why: Option<String>,
    pub stretches: Vec<StretchDto>,
    pub began: String,
    pub waited: Option<String>,
    pub ended: Option<String>,
    pub events: Vec<FeatureEventDto>,
    pub lines: Vec<FeatureLineDto>,
    pub left_out: Vec<LeftOutDto>,
    pub days: Vec<PieceTickDto>,
    pub has_spec: bool,
}

fn failed(problem: FeaturePageProblem) -> FeaturePageFailure {
    FeaturePageFailure { problem }
}

fn event_kind(kind: &EventKind) -> EventKindDto {
    match kind {
        EventKind::Agreed => EventKindDto::Agreed,
        EventKind::FailedCheck => EventKindDto::FailedCheck,
        EventKind::Question => EventKindDto::Question,
        EventKind::Merged => EventKindDto::Merged,
    }
}

fn event_dto(event: &FeatureEvent) -> FeatureEventDto {
    FeatureEventDto {
        number: event.number,
        kind: event_kind(&event.kind),
        place: event.place,
        title: event.title.clone(),
        when: event.when.clone(),
        body: event.body.clone(),
        choices: event
            .choices
            .iter()
            .map(|choice| EventChoiceDto {
                text: choice.text.clone(),
                chosen: choice.chosen,
            })
            .collect(),
        answer: event.answer.as_ref().map(|answer| EventAnswerDto {
            by: answer.by.clone(),
            text: answer.text.clone(),
            by_agent: answer.by_agent,
        }),
        did: event.did.clone(),
    }
}

fn left_out_dto(left_out: &LeftOut) -> LeftOutDto {
    LeftOutDto {
        text: left_out.text.clone(),
        decided_in: left_out.decided_in,
    }
}

fn line_dto(line: &FeatureLine) -> FeatureLineDto {
    FeatureLineDto {
        first: line.first.clone(),
        now: line.now.clone(),
        was: line.was.clone(),
        flag: line.flag.clone(),
        agreed_at_start: line.agreed_at_start,
        added_by: line.added_by,
        changed_by: line.changed_by,
        caused_by: line.caused_by.clone(),
    }
}

pub(crate) fn feature_page_dto(page: &FeaturePage) -> FeaturePageDto {
    FeaturePageDto {
        name: page.name.to_string(),
        title: page.title.as_str().to_owned(),
        project: page.project.clone(),
        what: page.what.clone(),
        why: page.why.clone(),
        stretches: page
            .stretches
            .iter()
            .map(|stretch| StretchDto {
                kind: kind_dto(stretch.kind),
                from: stretch.from,
                to: stretch.to,
            })
            .collect(),
        began: page.began.clone(),
        waited: page.waited.clone(),
        ended: page.ended.clone(),
        events: page.events.iter().map(event_dto).collect(),
        lines: page.lines.iter().map(line_dto).collect(),
        left_out: page.left_out.iter().map(left_out_dto).collect(),
        days: page.days.iter().map(tick_dto).collect(),
        has_spec: page.has_spec,
    }
}

impl BoardClient {
    pub fn feature_page(&self, name: String) -> Result<FeaturePageDto, FeaturePageFailure> {
        let runtime =
            runtime().map_err(|_unstartable| failed(FeaturePageProblem::RuntimeUnavailable))?;
        let name =
            ItemName::parse(&name).map_err(|_unnamed| failed(FeaturePageProblem::NoSuchFeature))?;
        let actions = FeaturePageActions {
            board: &self.api,
            projects: &self.api,
        };
        let shown = runtime.block_on(actions.load(&name)).map_err(|error| {
            failed(match error {
                LoadFeatureError::ServerUnreachable(_) => FeaturePageProblem::ServerUnreachable,
                LoadFeatureError::BoardUnavailable => FeaturePageProblem::BoardUnavailable,
                LoadFeatureError::ServerMisbehaved(_) => FeaturePageProblem::ServerMisbehaved,
                LoadFeatureError::NoSuchFeature => FeaturePageProblem::NoSuchFeature,
            })
        })?;
        Ok(feature_page_dto(&shown))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::under_way::StepKindDto;

    #[test]
    fn every_kind_of_event_has_a_kind_in_the_dto() {
        assert!(matches!(
            event_kind(&EventKind::Question),
            EventKindDto::Question
        ));
        assert!(matches!(
            event_kind(&EventKind::Merged),
            EventKindDto::Merged
        ));
    }

    #[test]
    fn a_step_kind_still_converts() {
        assert!(matches!(
            kind_dto(plumage_kernel::StepKind::Built),
            StepKindDto::Built
        ));
    }
}
