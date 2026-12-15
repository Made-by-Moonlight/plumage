use plumage_backend_domain::{Item, ItemState, Task};
use plumage_kernel::{ItemName, NameError, PlumeName, Tag};
use plumage_protocol::board::v1 as pb;

pub fn item(item: &Item) -> pb::Item {
    let state = match &item.state {
        ItemState::Open => pb::item::State::Open(pb::Open {}),
        ItemState::Claimed(claim) => pb::item::State::Claimed(pb::Claimed {
            plume: claim.plume.to_string(),
            claimed_at_ms: claim.claimed_at.get(),
            renewed_at_ms: claim.renewed_at.get(),
            expires_at_ms: claim.expires_at.get(),
        }),
        ItemState::Done(done) => pb::item::State::Done(pb::Done {
            plume: done.by.to_string(),
            done_at_ms: done.at.get(),
        }),
    };
    pb::Item {
        name: item.name.to_string(),
        title: item.title.as_str().to_owned(),
        verifies: match &item.task {
            Task::Work => String::new(),
            Task::Verify(work) => work.to_string(),
        },
        tags: item.tags.iter().map(Tag::to_string).collect(),
        added_at_ms: item.added_at.get(),
        state: Some(state),
    }
}

#[derive(Debug)]
pub struct FieldViolation {
    pub field: &'static str,
    pub problem: String,
}

pub fn name(field: &'static str, raw: &str) -> Result<ItemName, FieldViolation> {
    ItemName::parse(raw).map_err(|error| violation(field, &error))
}

pub fn plume(field: &'static str, raw: &str) -> Result<PlumeName, FieldViolation> {
    PlumeName::parse(raw).map_err(|error| violation(field, &error))
}

pub fn tag(field: &'static str, raw: &str) -> Result<Tag, FieldViolation> {
    Tag::parse(raw).map_err(|error| violation(field, &error))
}

pub fn title(field: &'static str, raw: &str) -> Result<plumage_kernel::Title, FieldViolation> {
    plumage_kernel::Title::parse(raw).map_err(|error: plumage_kernel::TitleError| FieldViolation {
        field,
        problem: error.to_string(),
    })
}

fn violation(field: &'static str, error: &NameError) -> FieldViolation {
    FieldViolation {
        field,
        problem: error.to_string(),
    }
}
