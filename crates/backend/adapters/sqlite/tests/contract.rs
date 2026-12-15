#[cfg(test)]
mod sqlite {
    use plumage_backend_app::ItemStore;
    use plumage_backend_sqlite::SqliteItemStore;
    use plumage_backend_testing::item_store_contract;
    use sqlx::SqlitePool;

    #[tokio::test]
    async fn keeps_the_item_store_contract() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let store = SqliteItemStore::open(&url).await.unwrap();

        assert_eq!(item_store_contract::run(&store).await, Ok(()));
    }

    #[tokio::test]
    async fn keeps_items_across_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("board.db").display());
        let first = SqliteItemStore::open(&url).await.unwrap();
        item_store_contract::run(&first).await.unwrap();
        drop(first);

        let reopened = SqliteItemStore::open(&url).await.unwrap();
        assert_eq!(reopened.list().await.unwrap().len(), 6);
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
}
