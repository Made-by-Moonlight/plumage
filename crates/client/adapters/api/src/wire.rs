use plumage_client_domain::{Card, CardState};
use plumage_kernel::{
    ItemKind, ItemName, NameError, PlumeName, Tag, Title, TitleError, UnixMillis,
};
use plumage_protocol::board::v1 as pb;

#[derive(Debug, thiserror::Error)]
pub enum WireError {
    #[error("the response has no item")]
    MissingItem,
    #[error("item {item:?} has no state")]
    MissingState { item: String },
    #[error("`{field}` holds an invalid name")]
    BadName {
        field: &'static str,
        #[source]
        source: NameError,
    },
    #[error("an item has an invalid title")]
    BadTitle(#[source] TitleError),
    #[error("error reason {0:?} is not one this client knows")]
    UnknownReason(String),
    #[error("the error has no reason attached")]
    NoReason,
}

fn name(field: &'static str, raw: &str) -> Result<ItemName, WireError> {
    ItemName::parse(raw).map_err(|source| WireError::BadName { field, source })
}

pub fn plume(field: &'static str, raw: &str) -> Result<PlumeName, WireError> {
    PlumeName::parse(raw).map_err(|source| WireError::BadName { field, source })
}

pub fn card(item: pb::Item) -> Result<Card, WireError> {
    let state = match item.state {
        None => return Err(WireError::MissingState { item: item.name }),
        Some(pb::item::State::Open(_)) => CardState::Open,
        Some(pb::item::State::Claimed(claim)) => CardState::Claimed {
            plume: plume("plume", &claim.plume)?,
            renewed_at: UnixMillis::new(claim.renewed_at_ms),
        },
        Some(pb::item::State::Done(done)) => CardState::Done {
            plume: plume("plume", &done.plume)?,
            at: UnixMillis::new(done.done_at_ms),
        },
    };
    let verifies = if item.verifies.is_empty() {
        None
    } else {
        Some(name("verifies", &item.verifies)?)
    };
    Ok(Card {
        name: name("name", &item.name)?,
        title: Title::parse(&item.title).map_err(WireError::BadTitle)?,
        kind: match verifies {
            Some(_) => ItemKind::Verification,
            None => ItemKind::Work,
        },
        verifies,
        tags: item
            .tags
            .iter()
            .map(|raw| {
                Tag::parse(raw).map_err(|source| WireError::BadName {
                    field: "tags",
                    source,
                })
            })
            .collect::<Result<_, _>>()?,
        added_at: UnixMillis::new(item.added_at_ms),
        state,
    })
}

#[cfg(test)]
mod tests {
    use plumage_client_domain::CardState;
    use plumage_kernel::ItemKind;
    use plumage_protocol::board::v1 as pb;

    use super::{WireError, card};

    fn item(state: Option<pb::item::State>) -> pb::Item {
        pb::Item {
            name: "verify-x".to_owned(),
            title: "Check x".to_owned(),
            verifies: "x".to_owned(),
            tags: vec!["auth".to_owned()],
            added_at_ms: 5,
            state,
        }
    }

    #[test]
    fn reads_items() {
        let parsed = card(item(Some(pb::item::State::Claimed(pb::Claimed {
            plume: "tawny".to_owned(),
            claimed_at_ms: 1,
            renewed_at_ms: 2,
            expires_at_ms: 3,
        }))))
        .unwrap();

        assert_eq!(parsed.kind, ItemKind::Verification);
        assert_eq!(parsed.verifies.unwrap().as_str(), "x");
        assert!(
            matches!(parsed.state, CardState::Claimed { plume, .. } if plume.as_str() == "tawny")
        );
    }

    #[test]
    fn rejects_items_it_cannot_read() {
        assert!(matches!(
            card(item(None)),
            Err(WireError::MissingState { .. })
        ));
        let mut bad = item(Some(pb::item::State::Open(pb::Open {})));
        bad.name = "Bad Name".to_owned();
        assert!(matches!(
            card(bad),
            Err(WireError::BadName { field: "name", .. })
        ));
        let mut bad = item(Some(pb::item::State::Open(pb::Open {})));
        bad.title = " ".to_owned();
        assert!(matches!(card(bad), Err(WireError::BadTitle(_))));
    }
}
