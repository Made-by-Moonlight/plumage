use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::time::Duration;

use plumage_backend_domain::{ClaimLimits, DefaultChecks, Lease, PauseLimit};
use plumage_backend_testing::{FixedClock, InMemoryItemStore};
use plumage_client_acp::{AcpHarnesses, Confinement, Limits as SessionLimits, shipped_definitions};
use plumage_client_api::GrpcBoardApi;
use plumage_client_app::{
    Admittance, AgentDoor, AgentSession, BoardApi, Draft, GitIdentity, HarnessSession, Harnesses,
    PermissionPolicy, RemoteAddress, RepoSource, Seat, SessionLaunch, ToolKind, Toolchain,
};
use plumage_client_domain::{Brief, Links};
use plumage_client_git::{GitWorkspaces, Identity, Limits};
use plumage_client_mcp::Door;
use plumage_client_testing::FakeSandbox;
use plumage_kernel::{Fault, Title, UnixMillis};
use tonic::transport::server::TcpIncoming;

const USAGE: &str = "usage: try_agent_tools <harness> <plumage-relay> <empty folder> [model]";
const LONGEST: Duration = Duration::from_mins(5);

fn fault<E: std::error::Error + Send + Sync + 'static>(error: E) -> Fault {
    Fault::new(error)
}

fn git(folder: &Path, args: &[&str]) -> Result<(), Fault> {
    let status = Command::new("git")
        .current_dir(folder)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=Trial", "-c", "user.email=trial@localhost"])
        .args(args)
        .status()
        .map_err(fault)?;
    if status.success() {
        Ok(())
    } else {
        Err(fault(std::io::Error::other(format!("git {args:?}"))))
    }
}

async fn set_up(home: &Path) -> Result<AgentSession<GrpcBoardApi, GitWorkspaces>, Fault> {
    let local = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
    let incoming = TcpIncoming::bind(local).map_err(fault)?;
    let url = format!("http://{}", incoming.local_addr().map_err(fault)?);
    tokio::spawn(plumage_server::serve(
        incoming,
        InMemoryItemStore::new(),
        FixedClock::at(UnixMillis::new(1_000_000)),
        plumage_server::UnconfiguredTracker,
        ClaimLimits {
            lease: Lease { ttl: LONGEST * 2 },
            pause: PauseLimit::default(),
        },
        DefaultChecks::default(),
    ));
    let author = home.join("author");
    std::fs::create_dir_all(&author).map_err(fault)?;
    git(home, &["init", "-q", "--bare", "-b", "main", "remote"])?;
    git(&author, &["init", "-q", "-b", "main"])?;
    std::fs::write(author.join("readme.txt"), "A trial.\n").map_err(fault)?;
    git(&author, &["add", "."])?;
    git(&author, &["commit", "-qm", "Start"])?;
    git(&author, &["push", "-q", "../remote", "main"])?;

    let api = GrpcBoardApi::new(&url).map_err(fault)?;
    let outcome = "The file hello.txt holds the single word hello.";
    let draft = Draft {
        name: "say-hello".parse().map_err(fault)?,
        title: Title::parse("Add hello.txt").map_err(fault)?,
        verifies: None,
        level: plumage_kernel::ItemLevel::Standard,
        tags: Vec::new(),
        brief: Brief {
            outcome: Some(outcome.parse().map_err(fault)?),
            repo: Some("trial".parse().map_err(fault)?),
            ..Brief::default()
        },
        links: Links::default(),
    };
    api.add(&draft).await.map_err(fault)?;
    let workspaces = GitWorkspaces::new(
        &home.join("data"),
        Identity {
            name: "Trial".to_owned(),
            email: "trial@localhost".to_owned(),
        },
        Limits::default(),
    )
    .map_err(fault)?;
    let source = RepoSource {
        name: "trial".parse().map_err(fault)?,
        remote: RemoteAddress::new(home.join("remote").to_string_lossy()),
        checks: Vec::new(),
    };
    let seat = Seat {
        craft: None,
        plume: "tawny".parse().map_err(fault)?,
        tags: Vec::new(),
        repo: source.clone(),
        repos: vec![source],
        model: None,
    };
    AgentSession::open(api, workspaces, seat)
        .await
        .map_err(fault)
}

async fn run(name: &str, relay: &str, home: &Path, model: Option<String>) -> Result<(), Fault> {
    let harness = shipped_definitions()
        .map_err(fault)?
        .into_iter()
        .find(|harness| harness.name == name)
        .ok_or_else(|| fault(std::io::Error::other("no such harness")))?;
    let session = set_up(home).await?;
    let workspace = session.folder().to_owned();
    let door = Door::open(&home.join("run"), relay).map_err(fault)?;
    let admitted = door.admit(session).map_err(fault)?;
    let launch = SessionLaunch {
        harness,
        workspace,
        mcp_servers: vec![admitted.mcp_server().clone()],
        instructions: String::new(),
        model,
        mode: None,
        permissions: PermissionPolicy::AllowOnly(vec![
            ToolKind::Read,
            ToolKind::Edit,
            ToolKind::Search,
            ToolKind::Execute,
            ToolKind::Think,
        ]),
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
    let running = AcpHarnesses::new(
        SessionLimits::default(),
        Confinement::new(Arc::new(FakeSandbox::new()), "/nonexistent"),
    )
    .start(&launch, Arc::new(()))
    .await
    .map_err(fault)?;
    let turn = async {
        let prompt = "Call the `whoami` tool of the plumage MCP server and do what it says.";
        println!(
            "turn: {:?}",
            tokio::time::timeout(LONGEST, running.prompt(prompt)).await
        );
        println!("stopped: {:?}", running.stop().await);
    };
    let watch = async {
        while let Some(event) = running.next_event().await {
            println!("{event:?}");
        }
    };
    tokio::join!(turn, watch);
    println!("standing: {:?}", admitted.standing());
    if let Some(session) = admitted.end().await {
        let said = std::fs::read_to_string(session.folder().join("hello.txt"));
        println!("hello.txt: {said:?}");
        git(session.folder(), &["log", "--oneline", "--stat"])?;
    }
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [name, relay, home, model @ ..] = args.as_slice() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(name, relay, &PathBuf::from(home), model.first().cloned()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error:?}");
            ExitCode::FAILURE
        }
    }
}
