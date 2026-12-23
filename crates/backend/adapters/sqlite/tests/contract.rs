#[cfg(test)]
mod sqlite {
    use plumage_backend_app::{ItemStore, UsageStore};
    use plumage_backend_sqlite::SqliteItemStore;
    use plumage_backend_testing::{
        chat_store_contract, item_store_contract, presence_store_contract, thread_store_contract,
        usage_store_contract,
    };
    use sqlx::SqlitePool;

    const OLD_CLAIM: &str = "INSERT INTO items (name, title, tags, outcome, added_at, state, plume, \
        claimed_at, renewed_at, expires_at, revision) \
        VALUES ('old-claim', 'Rotate tokens', '', 'They rotate.', 5, 'claimed', 'tawny', 10, 20, 30, 4)";

    const OLD_THREADS: [&str; 2] = [
        "INSERT INTO threads (id, title, tags, started_by, started_at, closed_by, closed_at, revision) \
         VALUES ('old-open', 'Old thread', '', 'ethan', 4, NULL, NULL, 1), \
         ('old-closed', 'Old thread', '', 'ethan', 3, 'ethan', 9, 1)",
        "INSERT INTO thread_messages (thread, number, by_name, at, body) \
         VALUES ('old-open', 1, 'heron', 5, 'first words'), ('old-open', 2, 'heron', 6, 'reply')",
    ];

    #[tokio::test]
    async fn keeps_the_item_store_contract() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let store = SqliteItemStore::open(&url).await.unwrap();

        assert_eq!(item_store_contract::run(&store).await, Ok(()));
    }

    #[tokio::test]
    async fn keeps_the_presence_store_contract() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let store = SqliteItemStore::open(&url).await.unwrap();

        assert_eq!(presence_store_contract::run(&store).await, Ok(()));
    }

    #[tokio::test]
    async fn keeps_the_usage_store_contract() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let store = SqliteItemStore::open(&url).await.unwrap();

        assert_eq!(usage_store_contract::run(&store).await, Ok(()));
    }

    #[tokio::test]
    async fn starts_with_the_prices_of_the_claude_models_each_dated() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let store = SqliteItemStore::open(&url).await.unwrap();

        let prices = store.prices().await.unwrap();
        let sonnet = prices
            .iter()
            .find(|price| price.model == "claude-sonnet-5-5")
            .unwrap();
        assert_eq!(sonnet.input.0, 2_000_000);
        assert_eq!(sonnet.output.0, 10_000_000);
        assert_eq!(sonnet.cache_read.map(|price| price.0), Some(100_000));
        assert_eq!(sonnet.cache_write, None);
        assert!(prices.iter().all(|price| price.set_at.get() > 0));
    }

    #[tokio::test]
    async fn keeps_the_chat_store_contract() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let store = SqliteItemStore::open(&url).await.unwrap();

        assert_eq!(chat_store_contract::run(&store).await, Ok(()));
    }

    #[tokio::test]
    async fn threads_stored_before_projects_become_projects() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let pool = SqlitePool::connect(&format!("{url}?mode=rwc"))
            .await
            .unwrap();
        sqlx::migrate!("./migrations")
            .run_to(26, &pool)
            .await
            .unwrap();
        for statement in OLD_THREADS {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }
        pool.close().await;

        let store = SqliteItemStore::open(&url).await.unwrap();
        assert_eq!(
            chat_store_contract::reads_chats_from_before_projects(&store).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn keeps_the_thread_store_contract() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let store = SqliteItemStore::open(&url).await.unwrap();

        assert_eq!(thread_store_contract::run(&store).await, Ok(()));
    }

    #[tokio::test]
    async fn keeps_items_across_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let first = SqliteItemStore::open(&url).await.unwrap();
        item_store_contract::run(&first).await.unwrap();
        drop(first);

        let reopened = SqliteItemStore::open(&url).await.unwrap();
        assert_eq!(reopened.list().await.unwrap().len(), 8);
    }

    #[tokio::test]
    async fn items_stored_before_briefs_still_load() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let pool = SqlitePool::connect(&format!("{url}?mode=rwc"))
            .await
            .unwrap();
        sqlx::migrate!("./migrations")
            .run_to(1, &pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO items (name, title, verifies, tags, added_at, state, plume, done_at, revision) \
             VALUES ('old-work', 'Rotate tokens', NULL, 'auth', 5, 'done', 'tawny', 9, 3), \
             ('verify-old-work', 'Check it', 'old-work', '', 6, 'open', NULL, NULL, 1)",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;

        let store = SqliteItemStore::open(&url).await.unwrap();
        assert_eq!(
            item_store_contract::reads_items_from_before_briefs(&store).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn claims_stored_before_pauses_still_load() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let pool = SqlitePool::connect(&format!("{url}?mode=rwc"))
            .await
            .unwrap();
        sqlx::migrate!("./migrations")
            .run_to(3, &pool)
            .await
            .unwrap();
        sqlx::query(OLD_CLAIM).execute(&pool).await.unwrap();
        pool.close().await;

        let store = SqliteItemStore::open(&url).await.unwrap();
        assert_eq!(
            item_store_contract::reads_claims_from_before_pauses(&store).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn submissions_stored_before_verdicts_still_load() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let pool = SqlitePool::connect(&format!("{url}?mode=rwc"))
            .await
            .unwrap();
        sqlx::migrate!("./migrations")
            .run_to(4, &pool)
            .await
            .unwrap();
        sqlx::query(OLD_CLAIM).execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO items (name, title, verifies, tags, added_at, state, plume, done_at, revision) \
             VALUES ('old-verify', 'Check it', 'old-claim', '', 6, 'done', 'snowy', 9, 3)",
        )
        .execute(&pool)
        .await
        .unwrap();
        for (name, summary) in [("old-claim", "Done."), ("old-verify", "PASS. All good.")] {
            sqlx::query("UPDATE items SET result_summary = ?2, result_commit = ?3 WHERE name = ?1")
                .bind(name)
                .bind(summary)
                .bind("a1".repeat(20))
                .execute(&pool)
                .await
                .unwrap();
        }
        pool.close().await;

        let store = SqliteItemStore::open(&url).await.unwrap();
        assert_eq!(
            item_store_contract::reads_submissions_from_before_verdicts(&store).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn items_stored_before_questions_can_be_asked_about() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let pool = SqlitePool::connect(&format!("{url}?mode=rwc"))
            .await
            .unwrap();
        sqlx::migrate!("./migrations")
            .run_to(5, &pool)
            .await
            .unwrap();
        sqlx::query(OLD_CLAIM).execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO item_progress (item, revision, plume, logged_at, done) \
             VALUES ('old-claim', 3, 'tawny', 6, 'Started')",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;

        let store = SqliteItemStore::open(&url).await.unwrap();
        assert_eq!(
            item_store_contract::asks_about_items_from_before_questions(&store).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn branches_stored_before_git_rules_still_load() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let store = SqliteItemStore::open(&url).await.unwrap();
        let pool = SqlitePool::connect(&url).await.unwrap();
        sqlx::query(
            "INSERT INTO items (name, title, tags, added_at, state, revision) \
             VALUES ('old-work', 'Rotate tokens', '', 5, 'open', 1)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO item_progress (item, revision, plume, logged_at, done, branch) \
             VALUES ('old-work', 2, 'tawny', 6, 'Started', '--upload-pack=x'), \
             ('old-work', 3, 'tawny', 7, 'Went on', 'plume/gamma')",
        )
        .execute(&pool)
        .await
        .unwrap();

        assert_eq!(
            item_store_contract::reads_branches_from_before_git_rules(&store).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn items_stored_before_curation_know_whether_they_were_claimed() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let pool = SqlitePool::connect(&format!("{url}?mode=rwc"))
            .await
            .unwrap();
        sqlx::migrate!("./migrations")
            .run_to(8, &pool)
            .await
            .unwrap();
        sqlx::query(OLD_CLAIM).execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO items (name, title, tags, added_at, state, revision, given_up_by) \
             VALUES ('never-claimed', 'Rotate tokens', '', 5, 'open', 1, ''), \
             ('given-back', 'Rotate tokens', '', 5, 'open', 3, 'tawny')",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;

        let store = SqliteItemStore::open(&url).await.unwrap();
        assert_eq!(
            item_store_contract::knows_which_items_from_before_curation_were_claimed(&store).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn designers_noted_before_repos_still_load() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let pool = SqlitePool::connect(&format!("{url}?mode=rwc"))
            .await
            .unwrap();
        sqlx::migrate!("./migrations")
            .run_to(9, &pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO designers (plume, repo, seen_at) VALUES ('tawny', 'plumage', 5)")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        let store = SqliteItemStore::open(&url).await.unwrap();
        assert_eq!(
            thread_store_contract::reads_designers_from_before_repos(&store).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn items_stored_before_levels_read_as_standard() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let pool = SqlitePool::connect(&format!("{url}?mode=rwc"))
            .await
            .unwrap();
        sqlx::migrate!("./migrations")
            .run_to(20, &pool)
            .await
            .unwrap();
        sqlx::query(OLD_CLAIM).execute(&pool).await.unwrap();
        pool.close().await;

        let store = SqliteItemStore::open(&url).await.unwrap();
        assert_eq!(
            item_store_contract::reads_items_from_before_levels(&store).await,
            Ok(())
        );
    }
}
