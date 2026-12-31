#[cfg(test)]
mod brain_actions {
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{
        BrainActions, BrainApi, BrainApiError, BrainFreshness, BrainHow, LoadBrainError,
        MOST_FOUND, SearchEntriesError,
    };
    use plumage_client_testing::FakeBoardApi;
    use plumage_kernel::{
        BrainEntry, BrainFreshness as Synced, CommitId, EntryKind, EntryName, Fault, Line, Prose,
        RepoName, Tag, UnixMillis,
    };

    fn entry(name: &str, text: &str, repo: &str, tag: &str) -> BrainEntry {
        BrainEntry {
            name: EntryName::parse(name).unwrap(),
            kind: EntryKind::Lesson,
            text: Prose::parse(text).unwrap(),
            repos: vec![RepoName::parse(repo).unwrap()],
            paths: vec![],
            tags: vec![Tag::parse(tag).unwrap()],
            links: vec![Line::parse("infra-deploys").unwrap()],
            confirmed_by: Some(CommitId::parse(&"b".repeat(40)).unwrap()),
            stale: false,
            over_limit: false,
            retired: false,
        }
    }

    fn brain() -> FakeBoardApi {
        let api = FakeBoardApi::new(UnixMillis::new(1_000_000));
        api.put_brain_entry(entry(
            "tokens-rotate",
            "Tokens rotate daily.",
            "plumage",
            "auth",
        ));
        api.put_brain_entry(entry(
            "infra-deploys",
            "Infra deploys the server.",
            "infra",
            "deploy",
        ));
        let mut retired = entry("gone", "Retired.", "plumage", "auth");
        retired.retired = true;
        api.put_brain_entry(retired);
        api.set_brain_freshness(Synced::Synced(UnixMillis::new(880_000)));
        api
    }

    fn fault() -> Fault {
        Fault::new(std::io::Error::other("injected"))
    }

    #[test]
    fn loads_the_whole_brain_without_what_was_retired() {
        let api = brain();
        let view = block_on(BrainActions { api: &api }.load()).unwrap();
        let names: Vec<_> = view.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["infra-deploys", "tokens-rotate"]);
        assert_eq!(
            view.freshness,
            BrainFreshness::Synced {
                ago: Duration::from_secs(120)
            }
        );
    }

    #[test]
    fn loads_the_pages_that_will_not_read() {
        let api = brain();
        api.put_broken_brain_page(EntryName::parse("hand-edited").unwrap(), "no front matter");
        let view = block_on(BrainActions { api: &api }.load()).unwrap();
        assert_eq!(view.broken.len(), 1);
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
            Some(BrainHow::NamesTheSearch)
        );
        assert!(!found.by_meaning);
    }

    #[test]
    fn a_search_asks_for_at_most_the_most_found() {
        assert_eq!(MOST_FOUND, 200);
    }

    #[test]
    fn blank_words_search_nothing() {
        let api = brain();
        assert_eq!(
            block_on(BrainActions { api: &api }.search("  ")).unwrap(),
            None
        );
    }

    #[test]
    fn says_why_the_brain_could_not_be_loaded() {
        let api = brain();
        let actions = BrainActions { api: &api };
        api.fail_next_brain(BrainApiError::Unreachable(fault()));
        assert!(matches!(
            block_on(actions.load()),
            Err(LoadBrainError::ServerUnreachable(_))
        ));
        api.fail_next_brain(BrainApiError::Unimplemented);
        assert!(matches!(
            block_on(actions.load()),
            Err(LoadBrainError::NoBrain)
        ));
        api.fail_next_brain(BrainApiError::BrainUnavailable);
        assert!(matches!(
            block_on(actions.load()),
            Err(LoadBrainError::BrainUnavailable)
        ));
        api.fail_next_brain(BrainApiError::BadResponse(fault()));
        assert!(matches!(
            block_on(actions.load()),
            Err(LoadBrainError::ServerMisbehaved(Some(_)))
        ));
        api.fail_next_brain(BrainApiError::NoRepo);
        assert!(matches!(
            block_on(actions.load()),
            Err(LoadBrainError::ServerMisbehaved(None))
        ));
    }

    #[test]
    fn says_why_a_search_failed() {
        let api = brain();
        let actions = BrainActions { api: &api };
        api.fail_next_brain(BrainApiError::Unreachable(fault()));
        assert!(matches!(
            block_on(actions.search("tokens")),
            Err(SearchEntriesError::ServerUnreachable(_))
        ));
        api.fail_next_brain(BrainApiError::Unimplemented);
        assert!(matches!(
            block_on(actions.search("tokens")),
            Err(SearchEntriesError::NoBrain)
        ));
        api.fail_next_brain(BrainApiError::BrainUnavailable);
        assert!(matches!(
            block_on(actions.search("tokens")),
            Err(SearchEntriesError::BrainUnavailable)
        ));
        api.fail_next_brain(BrainApiError::BadResponse(fault()));
        assert!(matches!(
            block_on(actions.search("tokens")),
            Err(SearchEntriesError::ServerMisbehaved(Some(_)))
        ));
        api.fail_next_brain(BrainApiError::BrainUnreachable);
        assert!(matches!(
            block_on(actions.search("tokens")),
            Err(SearchEntriesError::ServerMisbehaved(None))
        ));
    }

    #[test]
    fn the_empty_brain_loads_empty() {
        let api = FakeBoardApi::new(UnixMillis::new(1_000_000));
        assert_eq!(
            block_on(BrainActions { api: &api }.load()).unwrap().entries,
            []
        );
        assert!(block_on(api.list_brain()).is_ok());
    }
}
