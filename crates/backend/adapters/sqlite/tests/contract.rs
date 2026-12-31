#[cfg(test)]
mod sqlite {
    use plumage_backend_app::{ItemStore, UsageStore};
    use plumage_backend_sqlite::SqliteItemStore;
    use plumage_backend_testing::{
        aerie_store_contract, belonging_contract, chat_store_contract, idea_store_contract,
        item_store_contract, moved_design_contract, presence_store_contract, spec_store_contract,
        suspension_contract, usage_store_contract, work_wait_store_contract,
    };
    use sqlx::SqlitePool;

    const OLD_CLAIM: &str = "INSERT INTO items (name, title, tags, outcome, added_at, state, plume, \
        claimed_at, renewed_at, expires_at, revision) \
        VALUES ('old-claim', 'Rotate tokens', '', 'They rotate.', 5, 'claimed', 'tawny', 10, 20, 30, 4)";

    #[tokio::test]
    async fn keeps_the_item_store_contract() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let store = SqliteItemStore::open(&url).await.unwrap();

        assert_eq!(Box::pin(item_store_contract::run(&store)).await, Ok(()));
    }

    #[tokio::test]
    async fn keeps_the_presence_store_contract() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let store = SqliteItemStore::open(&url).await.unwrap();

        assert_eq!(presence_store_contract::run(&store).await, Ok(()));
    }

    #[tokio::test]
    async fn keeps_the_spec_store_contract() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let store = SqliteItemStore::open(&url).await.unwrap();

        assert_eq!(spec_store_contract::run(&store).await, Ok(()));
    }

    #[tokio::test]
    async fn keeps_the_idea_store_contract() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let store = SqliteItemStore::open(&url).await.unwrap();

        assert_eq!(idea_store_contract::run(&store).await, Ok(()));
    }

    #[tokio::test]
    async fn keeps_the_aerie_store_contract() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let store = SqliteItemStore::open(&url).await.unwrap();

        assert_eq!(aerie_store_contract::run(&store).await, Ok(()));
    }

    #[tokio::test]
    async fn keeps_the_work_wait_store_contract() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let store = SqliteItemStore::open(&url).await.unwrap();

        assert_eq!(work_wait_store_contract::run(&store).await, Ok(()));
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
    async fn items_there_already_are_given_a_project() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let pool = SqlitePool::connect(&format!("{url}?mode=rwc"))
            .await
            .unwrap();
        sqlx::migrate!("./migrations")
            .run_to(46, &pool)
            .await
            .unwrap();
        for statement in belonging_contract::BEFORE_ITEMS_HAD_A_PROJECT {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }
        pool.close().await;

        let store = SqliteItemStore::open(&url).await.unwrap();
        assert_eq!(
            belonging_contract::gives_the_items_there_already_a_project(&store).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn a_removed_project_leaves_its_items_with_none() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let store = SqliteItemStore::open(&url).await.unwrap();
        assert_eq!(
            belonging_contract::keeps_the_items_of_a_removed_project(&store).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn a_suspended_project_is_put_aside_and_taken_up_again() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let store = SqliteItemStore::open(&url).await.unwrap();
        assert_eq!(
            suspension_contract::puts_a_project_aside_and_takes_it_up_again(&store).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn old_design_moves_into_project_plumage() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let pool = SqlitePool::connect(&format!("{url}?mode=rwc"))
            .await
            .unwrap();
        sqlx::migrate!("./migrations")
            .run_to(30, &pool)
            .await
            .unwrap();
        for statement in moved_design_contract::BEFORE {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }
        pool.close().await;

        let store = SqliteItemStore::open(&url).await.unwrap();
        assert_eq!(
            moved_design_contract::moves_old_design_into_plumage(&store).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn finished_work_from_before_time_was_kept_shows_no_made_up_split() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let pool = SqlitePool::connect(&format!("{url}?mode=rwc"))
            .await
            .unwrap();
        sqlx::migrate!("./migrations")
            .run_to(31, &pool)
            .await
            .unwrap();
        for statement in item_store_contract::BEFORE_TIME_WAS_KEPT {
            sqlx::query(statement).execute(&pool).await.unwrap();
        }
        pool.close().await;

        let store = SqliteItemStore::open(&url).await.unwrap();
        assert_eq!(
            item_store_contract::reads_finished_work_from_before_time_was_kept(&store).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn keeps_items_across_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let first = SqliteItemStore::open(&url).await.unwrap();
        Box::pin(item_store_contract::run(&first)).await.unwrap();
        drop(first);

        let reopened = SqliteItemStore::open(&url).await.unwrap();
        assert_eq!(reopened.list().await.unwrap().len(), 9);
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
    async fn only_work_held_for_overlap_alone_is_released_by_the_held_back_migration() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let pool = SqlitePool::connect(&format!("{url}?mode=rwc"))
            .await
            .unwrap();
        sqlx::migrate!("./migrations")
            .run_to(33, &pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO items (name, title, tags, added_at, state, revision, needs_person, given_up_by) \
             VALUES ('overlap-only', 'A', '', 5, 'open', 1, 1, 'barn@600 owl@500'), \
             ('failed-checks', 'B', '', 5, 'open', 1, 1, 'barn@600 owl@500'), \
             ('mixed', 'C', '', 5, 'open', 1, 1, 'barn@600 owl@500'), \
             ('asked', 'D', '', 5, 'open', 1, 1, 'barn@600')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO questions (id, item) VALUES ('q1', 'asked')")
            .execute(&pool)
            .await
            .unwrap();
        let overlap =
            "Gave this item back, because it changes most of the same files as work in progress: x";
        let failed = "Gave this item back: checks failed 3 times";
        for (revision, (item, plume, done)) in [
            ("overlap-only", "barn", overlap),
            ("overlap-only", "owl", overlap),
            ("failed-checks", "barn", failed),
            ("failed-checks", "owl", failed),
            ("mixed", "barn", overlap),
            ("mixed", "owl", overlap),
            ("mixed", "owl", failed),
            ("asked", "barn", overlap),
        ]
        .into_iter()
        .zip(1_i64..)
        .map(|(row, revision)| (revision, row))
        {
            sqlx::query(
                "INSERT INTO item_progress (item, revision, plume, logged_at, done) \
                 VALUES (?, ?, ?, 1, ?)",
            )
            .bind(item)
            .bind(revision)
            .bind(plume)
            .bind(done)
            .execute(&pool)
            .await
            .unwrap();
        }
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();

        let rows: Vec<(String, i64)> =
            sqlx::query_as("SELECT name, needs_person FROM items ORDER BY name")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            rows,
            vec![
                ("asked".to_owned(), 1),
                ("failed-checks".to_owned(), 1),
                ("mixed".to_owned(), 1),
                ("overlap-only".to_owned(), 0),
            ]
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
