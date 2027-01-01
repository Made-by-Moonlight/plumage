use plumage_kernel::{
    ChatMessage, ItemName, PlumeName, ProjectId, Question, Statement, Title, ToldBuilder,
    UnixMillis, WorkId,
};

use crate::piece::{capitalized, count_words};
use crate::under_way::finished;
use crate::{Card, ItemDetail, ProgressEntry, Thread};

const GAVE_BACK: &str = "Gave this item back";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskedKind {
    Question,
    Approval,
    GivenBack,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullLink {
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub kind: AskedKind,
    pub item: ItemName,
    pub title: String,
    pub since: UnixMillis,
    pub why: Option<String>,
    pub discussed: bool,
    pub link: Option<PullLink>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pin {
    Asked(Asked),
    Decided { at: UnixMillis, decided: String },
    Calm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speaker {
    Person,
    Aerie,
    Plume,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TalkLine {
    pub speaker: Speaker,
    pub by: PlumeName,
    pub at: UnixMillis,
    pub paragraphs: Vec<String>,
    pub told: Option<ToldBuilder>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureThread {
    pub project: ProjectId,
    pub work: WorkId,
}

impl FeatureThread {
    pub fn of(card: &Card) -> Option<Self> {
        if let Some(thread) = Thread::of(card) {
            return Some(Self {
                project: thread.project,
                work: thread.work,
            });
        }
        Some(Self {
            project: card.project.clone()?,
            work: WorkId::of_item(&card.name),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureTalk {
    pub thread: Option<FeatureThread>,
    pub pin: Pin,
    pub lines: Vec<TalkLine>,
}

impl FeatureTalk {
    pub fn of(
        top: &ItemDetail,
        members: &[&ItemDetail],
        messages: &[ChatMessage],
        me: &PlumeName,
    ) -> Self {
        let asked = asked_of(top, members, messages, Some(me));
        let mut lines: Vec<TalkLine> = messages
            .iter()
            .map(|message| TalkLine {
                speaker: if &message.by == me {
                    Speaker::Person
                } else {
                    Speaker::Aerie
                },
                by: message.by.clone(),
                at: message.at,
                paragraphs: paragraphs(message.text.as_str()),
                told: message.told.clone(),
            })
            .collect();
        for detail in members {
            for question in &detail.questions {
                if lines
                    .iter()
                    .any(|line| line.speaker == Speaker::Plume && line.at == question.opening.at)
                {
                    continue;
                }
                lines.push(question_line(question));
            }
        }
        lines.sort_by_key(|line| line.at);
        let live = members
            .iter()
            .any(|detail| detail.card.withdrawn.is_none() && !finished(&detail.card));
        let pin = match (asked, last_told(messages)) {
            (Some(asked), _) => Pin::Asked(asked),
            (None, Some((at, told))) if live => Pin::Decided {
                at,
                decided: told.decided.as_str().to_owned(),
            },
            (None, Some(_) | None) => Pin::Calm,
        };
        Self {
            thread: FeatureThread::of(&top.card),
            pin,
            lines,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingOnPerson {
    pub item: ItemName,
    pub title: Title,
    pub outcome: Option<String>,
    pub judged: Vec<String>,
    pub asked: Asked,
    pub question: Option<Statement>,
    pub handover: Vec<ProgressEntry>,
}

const HANDOVER_NOTES: usize = 3;

impl WaitingOnPerson {
    pub fn of(top: &ItemDetail, members: &[&ItemDetail]) -> Option<Self> {
        let asked = asked_of(top, members, &[], None)?;
        let holder = members
            .iter()
            .find(|detail| detail.card.name == asked.item)
            .copied()
            .unwrap_or(top);
        let question = holder
            .card
            .question()
            .map(|question| question.statement().clone());
        let mut handover: Vec<ProgressEntry> = members
            .iter()
            .flat_map(|detail| detail.progress.iter().cloned())
            .collect();
        handover.sort_by_key(|entry| entry.at);
        let skip = handover.len().saturating_sub(HANDOVER_NOTES);
        Some(Self {
            item: asked.item.clone(),
            title: top.card.title.clone(),
            outcome: top
                .brief
                .outcome
                .as_ref()
                .map(|outcome| outcome.as_str().to_owned()),
            judged: top
                .brief
                .judge
                .iter()
                .map(|line| line.as_str().to_owned())
                .collect(),
            asked,
            question,
            handover: handover.into_iter().skip(skip).collect(),
        })
    }
}

pub(crate) fn last_told(messages: &[ChatMessage]) -> Option<(UnixMillis, &ToldBuilder)> {
    messages
        .iter()
        .rev()
        .find_map(|message| message.told.as_ref().map(|told| (message.at, told)))
}

fn paragraphs(text: &str) -> Vec<String> {
    text.split("\n\n")
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn question_line(question: &Question) -> TalkLine {
    let statement = question.statement();
    TalkLine {
        speaker: Speaker::Plume,
        by: question.asked_by().clone(),
        at: question.opening.at,
        paragraphs: vec![
            statement.question.as_str().to_owned(),
            statement.why_it_matters.as_str().to_owned(),
        ],
        told: None,
    }
}

fn discussed_since(messages: &[ChatMessage], since: UnixMillis, me: Option<&PlumeName>) -> bool {
    messages
        .iter()
        .any(|message| message.at >= since && Some(&message.by) == me)
}

pub(crate) fn asked_of(
    top: &ItemDetail,
    members: &[&ItemDetail],
    messages: &[ChatMessage],
    person: Option<&PlumeName>,
) -> Option<Asked> {
    let live: Vec<&&ItemDetail> = members
        .iter()
        .filter(|detail| detail.card.withdrawn.is_none() && !finished(&detail.card))
        .collect();
    if let Some((detail, question)) = live
        .iter()
        .find_map(|detail| detail.card.question().map(|question| (detail, question)))
    {
        let since = question.opening.at;
        return Some(Asked {
            kind: AskedKind::Question,
            item: detail.card.name.clone(),
            title: question.statement().question.as_str().to_owned(),
            since,
            why: None,
            discussed: discussed_since(messages, since, person),
            link: None,
        });
    }
    if let Some(detail) = live.iter().find(|detail| detail.card.merge_wait.is_some()) {
        let wait = detail.card.merge_wait.as_ref()?;
        let since = detail
            .steps
            .last()
            .map_or(detail.card.added_at, |step| step.started_at);
        let url = wait.pull_request.as_str().to_owned();
        return Some(Asked {
            kind: AskedKind::Approval,
            item: detail.card.name.clone(),
            title: "Approve this before it merges?".to_owned(),
            since,
            why: Some(wait.why.as_str().to_owned()),
            discussed: discussed_since(messages, since, person),
            link: Some(PullLink {
                label: pull_label(&url),
                url,
            }),
        });
    }
    if let Some(detail) = live
        .iter()
        .find(|detail| detail.card.needs_person && !detail.card.given_up.is_empty())
        .or_else(|| live.iter().find(|detail| detail.card.needs_person))
    {
        let given = given_back_notes(detail);
        let since = given.last().map_or_else(
            || top.steps.last().map_or(top.now, |step| step.started_at),
            |note| note.0,
        );
        let builders = detail.card.given_up.len().max(given.len());
        let title = match builders {
            0 | 1 => "Builders gave this back. How should it go on?".to_owned(),
            many => format!(
                "{} builders gave this back. How should it go on?",
                capitalized(&count_words(many))
            ),
        };
        return Some(Asked {
            kind: AskedKind::GivenBack,
            item: detail.card.name.clone(),
            title,
            since,
            why: given.last().map(|note| note.1.clone()),
            discussed: discussed_since(messages, since, person),
            link: None,
        });
    }
    live.iter().find_map(|detail| {
        let reason = detail.card.reason_for_person()?;
        let since = detail
            .steps
            .last()
            .map_or(detail.card.added_at, |step| step.started_at);
        Some(Asked {
            kind: AskedKind::Other,
            item: detail.card.name.clone(),
            title: reason,
            since,
            why: None,
            discussed: discussed_since(messages, since, person),
            link: None,
        })
    })
}

fn pull_label(url: &str) -> String {
    let number = url
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|tail| !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()));
    match number {
        Some(number) => format!("Read pull request {number}"),
        None => "Read the pull request".to_owned(),
    }
}

pub(crate) fn given_back_notes(detail: &ItemDetail) -> Vec<(UnixMillis, String)> {
    detail
        .progress
        .iter()
        .filter_map(|entry| {
            let done = entry.done.as_str();
            let rest = done.strip_prefix(GAVE_BACK)?;
            let reason = rest
                .trim_start_matches([':', ','])
                .trim_start()
                .trim_start_matches("because ")
                .lines()
                .next()
                .unwrap_or_default()
                .trim();
            let reason = first_sentence(reason);
            Some((entry.at, reason))
        })
        .collect()
}

fn first_sentence(text: &str) -> String {
    let cut = text.find(". ").map_or(text, |end| &text[..end]);
    cut.trim_end_matches('.').to_owned()
}
