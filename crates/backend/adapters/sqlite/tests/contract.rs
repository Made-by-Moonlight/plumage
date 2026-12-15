#[cfg(test)]
mod sqlite {
    use plumage_backend_app::ItemStore;
    use plumage_backend_sqlite::SqliteItemStore;
    use plumage_backend_testing::item_store_contract;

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
        assert_eq!(reopened.list().await.unwrap().len(), 3);
    }
}
