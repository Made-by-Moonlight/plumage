use plumage_client_app::{
    Asked, AskedKind, EventKind, FeatureEvent, FeatureLine, FeaturePage, FeaturePageActions,
    LeftOut, LoadFeatureError, TalkLine, TalkPin as Pin, TalkSpeaker as Speaker,
};
use plumage_kernel::{ItemName, UnixMillis};

use super::pieces::{PieceTickDto, tick_dto};
use super::under_way::{StretchDto, kind_dto};
use super::{BoardClient, clock, day_label, person, runtime};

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
    pub origin: String,
    pub fresh: bool,
}

pub struct HappenedDto {
    pub title: String,
    pub when: String,
}

#[derive(Clone, Copy)]
pub enum PinKindDto {
    NeedsYou,
    Decided,
    Calm,
}

pub struct LinkDto {
    pub label: String,
    pub url: String,
}

pub struct PinDto {
    pub kind: PinKindDto,
    pub heading: String,
    pub title: String,
    pub said: String,
    pub why: Option<String>,
    pub link: Option<LinkDto>,
}

#[derive(Clone, Copy)]
pub enum SpeakerDto {
    Person,
    Aerie,
    Plume,
}

pub struct TalkLineDto {
    pub speaker: SpeakerDto,
    pub name: String,
    pub clock: String,
    pub day: Option<String>,
    pub paragraphs: Vec<String>,
    pub told: Option<String>,
}

pub struct ThreadDto {
    pub project: String,
    pub work: String,
    pub title: String,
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
    pub judged: Vec<String>,
    pub judged_why: String,
    pub happened: Vec<HappenedDto>,
    pub pin: PinDto,
    pub talk: Vec<TalkLineDto>,
    pub thread: Option<ThreadDto>,
    pub hint: String,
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
        origin: line.origin.clone(),
        fresh: line.fresh,
    }
}

fn asked_said(asked: &Asked) -> String {
    let at = clock(asked.since);
    match (&asked.kind, asked.discussed) {
        (AskedKind::Question | AskedKind::Other, true) => {
            "Still open. Nothing is decided until you say so.".to_owned()
        }
        (AskedKind::Question, false) => {
            format!("Asked at {at}. The work has stopped until this is decided.")
        }
        (AskedKind::Approval, _) => match &asked.why {
            Some(why) => format!(
                "It is built and checked. {}. You approve it on its pull request.",
                why.trim_end_matches('.')
            ),
            None => "It is built and checked. You approve it on its pull request.".to_owned(),
        },
        (AskedKind::GivenBack, true) => {
            "Still open. Nobody starts it again until you decide.".to_owned()
        }
        (AskedKind::GivenBack, false) => {
            format!("Stopped at {at}. Nobody starts it again until this is decided.")
        }
        (AskedKind::Other, false) => {
            format!("Stopped at {at}. Nothing goes on until this is decided.")
        }
    }
}

fn asked_why(asked: &Asked) -> Option<String> {
    let why = asked.why.as_ref()?;
    Some(match asked.kind {
        AskedKind::GivenBack => format!("Last given back: {why}."),
        AskedKind::Approval | AskedKind::Question | AskedKind::Other => return None,
    })
}

fn pin_dto(pin: &Pin) -> PinDto {
    match pin {
        Pin::Asked(asked) => PinDto {
            kind: PinKindDto::NeedsYou,
            heading: "Needs you".to_owned(),
            title: asked.title.clone(),
            said: asked_said(asked),
            why: asked_why(asked),
            link: asked.link.as_ref().map(|link| LinkDto {
                label: link.label.clone(),
                url: link.url.clone(),
            }),
        },
        Pin::Decided { at, decided } => PinDto {
            kind: PinKindDto::Decided,
            heading: format!("Decided at {}", clock(*at)),
            title: decided.clone(),
            said: "The work is carrying on. Write here to change it.".to_owned(),
            why: None,
            link: None,
        },
        Pin::Calm => PinDto {
            kind: PinKindDto::Calm,
            heading: String::new(),
            title: "Talk about this work".to_owned(),
            said: "Nothing waits for you here.".to_owned(),
            why: None,
            link: None,
        },
    }
}

fn talk_dto(lines: &[TalkLine], now: UnixMillis) -> Vec<TalkLineDto> {
    let mut last_day: Option<String> = None;
    lines
        .iter()
        .map(|line| {
            let day = day_label(now, line.at);
            let new_day = (last_day.as_ref() != Some(&day)).then(|| day.clone());
            last_day = Some(day);
            let (speaker, name) = match line.speaker {
                Speaker::Person => (SpeakerDto::Person, "You".to_owned()),
                Speaker::Aerie => (SpeakerDto::Aerie, "Aerie".to_owned()),
                Speaker::Plume => (SpeakerDto::Plume, line.by.to_string()),
            };
            TalkLineDto {
                speaker,
                name,
                clock: clock(line.at),
                day: new_day,
                paragraphs: line.paragraphs.clone(),
                told: line.told.as_ref().map(|told| told.told.as_str().to_owned()),
            }
        })
        .collect()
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
        judged: page.judged.clone(),
        judged_why: page.judged_why.clone(),
        happened: page
            .happened
            .iter()
            .map(|row| HappenedDto {
                title: row.title.clone(),
                when: row.when.clone(),
            })
            .collect(),
        pin: pin_dto(&page.talk.pin),
        talk: talk_dto(&page.talk.lines, page.now),
        thread: page.talk.thread.as_ref().map(|thread| ThreadDto {
            project: thread.project.to_string(),
            work: thread.work.to_string(),
            title: page.title.as_str().to_owned(),
        }),
        hint: match page.talk.pin {
            Pin::Asked(_) => "Ask, disagree or decide",
            Pin::Decided { .. } | Pin::Calm => "Ask about this work, or change something",
        }
        .to_owned(),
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
        let shown = runtime
            .block_on(actions.load(&name, &person()))
            .map_err(|error| {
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
