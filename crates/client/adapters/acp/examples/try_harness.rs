use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use plumage_client_acp::{AcpHarnesses, Confinement, Limits as SessionLimits, shipped_definitions};
use plumage_client_app::{
    EnvVar, GitIdentity, HarnessSession, Harnesses, McpServer, PermissionPolicy, SessionLaunch,
    ToolKind, Toolchain,
};
use plumage_client_testing::FakeSandbox;

const USAGE: &str =
    "usage: try_harness <harness> <workspace> <model or -> <prompt> <mcp command> [mcp args...]";

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [name, workspace, model, prompt, command, rest @ ..] = args.as_slice() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let harness = match shipped_definitions() {
        Ok(shipped) => shipped.into_iter().find(|harness| &harness.name == name),
        Err(error) => {
            eprintln!("{error:?}");
            return ExitCode::FAILURE;
        }
    };
    let Some(harness) = harness else {
        eprintln!("no harness is called {name}");
        return ExitCode::from(2);
    };
    let launch = SessionLaunch {
        harness,
        workspace: PathBuf::from(workspace),
        mcp_servers: vec![McpServer {
            name: "plumage".to_owned(),
            command: command.clone(),
            args: rest.to_vec(),
            env: std::env::vars()
                .filter(|(name, _)| name.starts_with("STUB_"))
                .map(|(name, value)| EnvVar { name, value })
                .collect(),
            always_allowed: true,
        }],
        instructions: "End every final message with the token ZQX.".to_owned(),
        model: (model != "-").then(|| model.clone()),
        mode: None,
        permissions: PermissionPolicy::AllowOnly(vec![ToolKind::Execute]),
        resume: None,
        toolchain: Toolchain::default(),
        builds: true,
        identity: GitIdentity {
            name: "Test".to_owned(),
            email: "test@localhost".to_owned(),
        },
        command: None,
        mirrors: Vec::new(),
    };
    let session = match AcpHarnesses::new(
        SessionLimits::default(),
        Confinement::new(Arc::new(FakeSandbox::new()), "/nonexistent"),
    )
    .start(&launch, Arc::new(()))
    .await
    {
        Ok(session) => session,
        Err(error) => {
            eprintln!("{error:?}");
            return ExitCode::FAILURE;
        }
    };
    println!("started {}", session.id().as_str());
    let turn = async {
        let end = session.prompt(prompt).await;
        println!("turn ended: {end:?}");
        println!("stopped: {:?}", session.stop().await);
    };
    let watch = async {
        while let Some(event) = session.next_event().await {
            println!("{event:?}");
        }
    };
    tokio::join!(turn, watch);
    ExitCode::SUCCESS
}
