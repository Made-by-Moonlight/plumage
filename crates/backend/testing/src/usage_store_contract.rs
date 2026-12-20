use plumage_backend_app::UsageStore;
use plumage_backend_domain::{DesignUsage, SessionUsage};
use plumage_kernel::{ItemName, PlumeName, ThreadId, TokenUsage, UnixMillis};

pub use crate::item_store_contract::Breach;
use crate::item_store_contract::{ensure, must};

fn valid<T, E: std::fmt::Debug>(result: Result<T, E>) -> Result<T, Breach> {
    must(result, "fixture values are valid")
}

fn report(
    item: &str,
    session: &str,
    started: i64,
    model: Option<&str>,
    usage: Option<TokenUsage>,
) -> Result<SessionUsage, Breach> {
    Ok(SessionUsage {
        item: valid(ItemName::parse(item))?,
        plume: valid(PlumeName::parse("wren"))?,
        session: session.to_owned(),
        started_at: UnixMillis::new(started),
        harness: "claude".to_owned(),
        model: model.map(str::to_owned),
        usage,
    })
}

fn tokens(input: u64) -> TokenUsage {
    TokenUsage {
        input,
        output: input * 2,
        cache_read: input * 3,
        cache_write: input * 4,
    }
}

async fn keeps_the_last_report_of_each_run<S: UsageStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps the last report of each run, and every run apart, oldest first";
    let reports = [
        report("rotate-tokens", "s2", 20, Some("m"), Some(tokens(5)))?,
        report("rotate-tokens", "s1", 10, Some("m"), Some(tokens(1)))?,
        report("rotate-tokens", "s2", 20, Some("m"), Some(tokens(7)))?,
        report("rotate-tokens", "s1", 30, None, None)?,
        report("other-item", "s1", 10, Some("m"), Some(tokens(9)))?,
    ];
    for report in &reports {
        must(store.record_usage(report).await, check)?;
    }
    let found = must(
        store
            .usages(&valid(ItemName::parse("rotate-tokens"))?)
            .await,
        check,
    )?;
    let expected = [
        report("rotate-tokens", "s1", 10, Some("m"), Some(tokens(1)))?,
        report("rotate-tokens", "s2", 20, Some("m"), Some(tokens(7)))?,
        report("rotate-tokens", "s1", 30, None, None)?,
    ];
    ensure(found == expected, check, &found)
}

async fn knows_no_runs_of_an_item_nobody_reported<S: UsageStore>(store: &S) -> Result<(), Breach> {
    let check = "knows no runs of an item nobody reported";
    let found = must(
        store.usages(&valid(ItemName::parse("quiet-item"))?).await,
        check,
    )?;
    ensure(found.is_empty(), check, &found)
}

fn design_report(
    thread: &str,
    session: &str,
    started: i64,
    usage: Option<TokenUsage>,
) -> Result<DesignUsage, Breach> {
    Ok(DesignUsage {
        thread: valid(ThreadId::parse(thread))?,
        plume: valid(PlumeName::parse("finch"))?,
        session: session.to_owned(),
        started_at: UnixMillis::new(started),
        harness: "claude".to_owned(),
        model: Some("m".to_owned()),
        usage,
    })
}

async fn keeps_the_last_design_report_of_each_run<S: UsageStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps the last design report of each run, apart from the items' runs";
    let reports = [
        design_report("frame-it", "d2", 20, Some(tokens(5)))?,
        design_report("frame-it", "d1", 10, Some(tokens(1)))?,
        design_report("frame-it", "d2", 20, Some(tokens(7)))?,
        design_report("frame-it", "d1", 30, None)?,
        design_report("other-thread", "d1", 10, Some(tokens(9)))?,
    ];
    for report in &reports {
        must(store.record_design_usage(report).await, check)?;
    }
    let found = must(
        store
            .design_usages(&valid(ThreadId::parse("frame-it"))?)
            .await,
        check,
    )?;
    let expected = [
        design_report("frame-it", "d1", 10, Some(tokens(1)))?,
        design_report("frame-it", "d2", 20, Some(tokens(7)))?,
        design_report("frame-it", "d1", 30, None)?,
    ];
    ensure(found == expected, check, &found)
}

async fn orders_prices_by_model<S: UsageStore>(store: &S) -> Result<(), Breach> {
    let check = "orders prices by model";
    let prices = must(store.prices().await, check)?;
    let models: Vec<&String> = prices.iter().map(|price| &price.model).collect();
    let mut sorted = models.clone();
    sorted.sort();
    ensure(models == sorted, check, &models)
}

pub async fn run<S: UsageStore>(store: &S) -> Result<(), Breach> {
    keeps_the_last_report_of_each_run(store).await?;
    knows_no_runs_of_an_item_nobody_reported(store).await?;
    keeps_the_last_design_report_of_each_run(store).await?;
    orders_prices_by_model(store).await
}
