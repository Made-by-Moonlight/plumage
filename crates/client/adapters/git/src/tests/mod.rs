mod attacks;
mod bench;
mod checkout;
mod cleaning;
mod craft;
mod identity;
mod inspecting;
mod large;
mod leaving;
mod leftovers;
mod logins;
mod needs;
mod pulling;
mod recovery;
mod remote;
mod replay;
mod server;

use plumage_client_testing::workspace_contract;

use bench::Bench;

#[tokio::test]
async fn keeps_the_workspace_contract() {
    let bench = Bench::empty();
    assert_eq!(
        workspace_contract::run(&bench.workspaces, &bench, &bench.repo()).await,
        Ok(())
    );
}

#[tokio::test]
async fn keeps_the_contract_on_a_repo_with_longer_commit_ids() {
    let bench = Bench::with_format("sha256");
    assert_eq!(
        workspace_contract::run(&bench.workspaces, &bench, &bench.repo()).await,
        Ok(())
    );
}
