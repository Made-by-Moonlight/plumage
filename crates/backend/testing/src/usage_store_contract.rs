use plumage_backend_app::UsageStore;
use plumage_backend_domain::{DesignUsage, LandedPictures, MarkedStep, ModelPrice, SessionUsage};
use plumage_kernel::{ItemName, Line, Micros, PlumeName, StepKind, TokenUsage, UnixMillis, WorkId};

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
        ended_at: None,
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
    work: &str,
    session: &str,
    started: i64,
    usage: Option<TokenUsage>,
) -> Result<DesignUsage, Breach> {
    Ok(DesignUsage {
        work: valid(WorkId::parse(work))?,
        plume: valid(PlumeName::parse("finch"))?,
        session: session.to_owned(),
        started_at: UnixMillis::new(started),
        ended_at: None,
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
        design_report("other-work", "d1", 10, Some(tokens(9)))?,
    ];
    for report in &reports {
        must(store.record_design_usage(report).await, check)?;
    }
    let found = must(
        store
            .design_usages(&valid(WorkId::parse("frame-it"))?)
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

async fn lists_only_the_runs_that_started_since_a_time<S: UsageStore>(
    store: &S,
) -> Result<(), Breach> {
    let check = "lists only the runs, of items and work, that started since a time";
    let before = report("since-item", "s1", 1_000_000, Some("m"), Some(tokens(1)))?;
    let at = report("since-item", "s2", 2_000_000, Some("m"), Some(tokens(2)))?;
    let after = report("since-item", "s3", 3_000_000, None, None)?;
    let design_before = design_report("since-work", "d1", 1_999_999, Some(tokens(3)))?;
    let design_at = design_report("since-work", "d2", 2_000_000, None)?;
    for run in [&after, &before, &at] {
        must(store.record_usage(run).await, check)?;
    }
    for run in [&design_at, &design_before] {
        must(store.record_design_usage(run).await, check)?;
    }
    let since = UnixMillis::new(2_000_000);
    let found = must(store.usages_since(since).await, check)?;
    ensure(found == [at, after], check, &found)?;
    let designs = must(store.design_usages_since(since).await, check)?;
    ensure(designs == [design_at], check, &designs)
}

async fn orders_prices_by_model<S: UsageStore>(store: &S) -> Result<(), Breach> {
    let check = "orders prices by model";
    let prices = must(store.prices().await, check)?;
    let models: Vec<&String> = prices.iter().map(|price| &price.model).collect();
    let mut sorted = models.clone();
    sorted.sort();
    ensure(models == sorted, check, &models)
}

async fn replaces_the_price_of_a_model<S: UsageStore>(store: &S) -> Result<(), Breach> {
    let check = "replaces the price of a model and adds a new one";
    let price = |model: &str, input: u64, set_at: i64| ModelPrice {
        model: model.to_owned(),
        input: Micros(input),
        output: Micros(input * 5),
        cache_read: Some(Micros(input / 10)),
        cache_write: None,
        set_at: UnixMillis::new(set_at),
    };
    must(
        store.replace_price(&price("contract-model", 1, 5)).await,
        check,
    )?;
    must(
        store.replace_price(&price("contract-model", 2, 9)).await,
        check,
    )?;
    let prices = must(store.prices().await, check)?;
    let found: Vec<&ModelPrice> = prices
        .iter()
        .filter(|price| price.model == "contract-model")
        .collect();
    ensure(found == [&price("contract-model", 2, 9)], check, &found)
}

async fn keeps_when_a_run_ended<S: UsageStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps when a run ended, and replaces it with the last report";
    let item = valid(ItemName::parse("ended-item"))?;
    let mut run = report("ended-item", "s1", 10, Some("m"), None)?;
    must(store.record_usage(&run).await, check)?;
    run.ended_at = Some(UnixMillis::new(25));
    must(store.record_usage(&run).await, check)?;
    let found = must(store.usages(&item).await, check)?;
    ensure(found == [run], check, &found)?;
    let mut design = design_report("ended-work", "d1", 10, None)?;
    design.ended_at = Some(UnixMillis::new(12));
    must(store.record_design_usage(&design).await, check)?;
    let found = must(
        store
            .design_usages(&valid(WorkId::parse("ended-work"))?)
            .await,
        check,
    )?;
    ensure(found == [design], check, &found)
}

async fn keeps_the_steps_of_an_item<S: UsageStore>(store: &S) -> Result<(), Breach> {
    let check = "keeps each step of an item with its end, and opens no second step of a kind";
    let item = valid(ItemName::parse("stepped-item"))?;
    let other = valid(ItemName::parse("other-stepped-item"))?;
    let at = UnixMillis::new;
    must(
        store
            .begin_step(&item, StepKind::WaitingForPerson, at(10))
            .await,
        check,
    )?;
    must(
        store
            .begin_step(&item, StepKind::WaitingForPerson, at(11))
            .await,
        check,
    )?;
    must(
        store
            .begin_step(&other, StepKind::WaitingForPerson, at(12))
            .await,
        check,
    )?;
    must(
        store
            .end_steps(&item, StepKind::WaitingForPerson, at(20))
            .await,
        check,
    )?;
    must(
        store
            .end_steps(&item, StepKind::WaitingForPerson, at(30))
            .await,
        check,
    )?;
    must(
        store.begin_step(&item, StepKind::Merged, at(40)).await,
        check,
    )?;
    let found = must(store.marked_steps(&item).await, check)?;
    let expected = [
        MarkedStep {
            kind: StepKind::WaitingForPerson,
            started_at: at(10),
            ended_at: Some(at(20)),
        },
        MarkedStep {
            kind: StepKind::Merged,
            started_at: at(40),
            ended_at: None,
        },
    ];
    ensure(found == expected, check, &found)
}

async fn keeps_steps_of_one_kind_that_begin_in_the_same_millisecond<S: UsageStore>(
    store: &S,
) -> Result<(), Breach> {
    let check = "keeps every step of a kind, also when they begin in the same millisecond";
    let item = valid(ItemName::parse("same-millisecond-item"))?;
    let at = UnixMillis::new;
    for _ in 0..2 {
        must(
            store.begin_step(&item, StepKind::Waiting, at(5)).await,
            check,
        )?;
        must(
            store.end_steps(&item, StepKind::Waiting, at(5)).await,
            check,
        )?;
    }
    must(
        store.begin_step(&item, StepKind::Waiting, at(5)).await,
        check,
    )?;
    let found = must(store.marked_steps(&item).await, check)?;
    let step = |ended_at| MarkedStep {
        kind: StepKind::Waiting,
        started_at: at(5),
        ended_at,
    };
    let expected = [step(Some(at(5))), step(Some(at(5))), step(None)];
    ensure(found == expected, check, &found)
}

async fn keeps_the_first_pictures_reported_for_an_item<S: UsageStore>(
    store: &S,
) -> Result<(), Breach> {
    let check = "keeps the pictures first reported for an item, and lists those since a time";
    let item = valid(ItemName::parse("pictured-item"))?;
    let other = valid(ItemName::parse("other-pictured-item"))?;
    let at = UnixMillis::new;
    let line = |text: &str| valid(Line::parse(text));
    let first = [line("pictures/b.png")?, line("pictures/a.png")?];
    must(store.keep_pictures(&item, at(100), &first).await, check)?;
    must(
        store
            .keep_pictures(&item, at(200), &[line("pictures/c.png")?])
            .await,
        check,
    )?;
    must(
        store
            .keep_pictures(&other, at(50), &[line("pictures/d.png")?])
            .await,
        check,
    )?;
    let found = must(store.landed_pictures(at(60)).await, check)?;
    let expected = [LandedPictures {
        item: item.clone(),
        at: at(100),
        pictures: vec![line("pictures/a.png")?, line("pictures/b.png")?],
    }];
    ensure(found == expected, check, &found)?;
    let all = must(store.landed_pictures(at(0)).await, check)?;
    ensure(
        all.iter().map(|one| &one.item).eq([&other, &item]),
        check,
        &all,
    )
}

pub async fn run<S: UsageStore>(store: &S) -> Result<(), Breach> {
    keeps_the_first_pictures_reported_for_an_item(store).await?;
    keeps_the_last_report_of_each_run(store).await?;
    knows_no_runs_of_an_item_nobody_reported(store).await?;
    keeps_the_last_design_report_of_each_run(store).await?;
    keeps_when_a_run_ended(store).await?;
    keeps_the_steps_of_an_item(store).await?;
    keeps_steps_of_one_kind_that_begin_in_the_same_millisecond(store).await?;
    lists_only_the_runs_that_started_since_a_time(store).await?;
    orders_prices_by_model(store).await?;
    replaces_the_price_of_a_model(store).await
}
