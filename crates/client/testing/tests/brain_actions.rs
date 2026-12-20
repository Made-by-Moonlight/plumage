#[cfg(test)]
mod brain_actions {
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{
        BrainActions, BrainApi, BrainApiError, BrainEntry, BrainView, LoadBrainError, MOST_FOUND,
        SearchEntriesError,
    };
    use plumage_client_domain::{EntryKind, Freshness, How};
    use plumage_client_testing::FakeBrainApi;
    use plumage_kernel::{CommitId, EntryName, RepoName, Tag};

    fn entry(name: &str, text: &str, repo: &str, tag: &str) -> BrainEntry {
        BrainEntry {
            name: EntryName::parse(name).unwrap(),
            kind: EntryKind::Lesson,
            text: text.to_owned(),
            repos: vec![RepoName::parse(repo).unwrap()],
            paths: vec![],
            tags: vec![Tag::parse(tag).unwrap()],
            links: vec![],
            confirmed_at: CommitId::parse(&"b".repeat(40)).unwrap(),
            stale: false,
            over_limit: false,
        }
    }

    fn brain() -> FakeBrainApi {
        FakeBrainApi::new(BrainView {
            entries: vec![
                entry("tokens-rotate", "Tokens rotate daily.", "plumage", "auth"),
                entry(
                    "infra-deploys",
                    "Infra deploys the server.",
                    "infra",
                    "deploy",
                ),
            ],
            broken: vec![],
            freshness: Freshness::Synced {
                ago: Duration::from_secs(120),
            },
            limit: 600,
        })
    }

    #[test]
    fn loads_the_whole_brain() {
        let api = brain();
        let view = block_on(BrainActions { api: &api }.load()).unwrap();
        assert_eq!(view.entries.len(), 2);
        assert_eq!(
            view.freshness,
            Freshness::Synced {
                ago: Duration::from_secs(120)
            }
        );
    }

    #[test]
    fn a_search_brings_back_what_matches_best_first() {
        let api = brain();
        let found = block_on(BrainActions { api: &api }.search("  deploy the server ")).unwrap();
        let found = found.unwrap();
        let names: Vec<_> = found.matches.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["infra-deploys"]);
        assert_eq!(
            found.matches.first().map(|m| m.how),
            Some(How::NamesTheSearch)
        );
        assert_eq!(
            api.searches(),
            [("deploy the server".to_owned(), MOST_FOUND)]
        );
    }

    #[test]
    fn blank_words_search_nothing() {
        let api = brain();
        assert_eq!(
            block_on(BrainActions { api: &api }.search("  ")).unwrap(),
            None
        );
        assert_eq!(api.searches(), []);
    }

    #[test]
    fn says_why_the_brain_could_not_be_loaded() {
        let api = brain();
        let actions = BrainActions { api: &api };
        api.set_unreachable();
        assert!(matches!(
            block_on(actions.load()),
            Err(LoadBrainError::ServerUnreachable(_))
        ));
        api.set_not_served();
        assert!(matches!(
            block_on(actions.load()),
            Err(LoadBrainError::NoBrain)
        ));
        api.set_unavailable();
        assert!(matches!(
            block_on(actions.load()),
            Err(LoadBrainError::BrainUnavailable)
        ));
        api.set_garbled();
        assert!(matches!(
            block_on(actions.load()),
            Err(LoadBrainError::ServerMisbehaved(Some(_)))
        ));
    }

    #[test]
    fn says_why_a_search_failed() {
        let api = brain();
        let actions = BrainActions { api: &api };
        api.set_unreachable();
        assert!(matches!(
            block_on(actions.search("tokens")),
            Err(SearchEntriesError::ServerUnreachable(_))
        ));
        api.set_not_served();
        assert!(matches!(
            block_on(actions.search("tokens")),
            Err(SearchEntriesError::NoBrain)
        ));
        api.set_unavailable();
        assert!(matches!(
            block_on(actions.search("tokens")),
            Err(SearchEntriesError::BrainUnavailable)
        ));
        api.set_garbled();
        assert!(matches!(
            block_on(actions.search("tokens")),
            Err(SearchEntriesError::ServerMisbehaved(Some(_)))
        ));
    }

    #[test]
    fn the_empty_brain_loads_empty() {
        let api = FakeBrainApi::empty();
        assert_eq!(
            block_on(BrainActions { api: &api }.load()).unwrap().entries,
            []
        );
    }

    #[test]
    fn the_port_names_every_answer_the_server_can_give() {
        let api = brain();
        api.set_unreachable();
        assert!(matches!(
            block_on(api.brain()),
            Err(BrainApiError::Unreachable(_))
        ));
        api.set_not_served();
        assert!(matches!(
            block_on(api.search("tokens", 3)),
            Err(BrainApiError::NotServed)
        ));
        api.set_unavailable();
        assert!(matches!(
            block_on(api.brain()),
            Err(BrainApiError::Unavailable)
        ));
        api.set_garbled();
        assert!(matches!(
            block_on(api.brain()),
            Err(BrainApiError::BadResponse(_))
        ));
    }
}
