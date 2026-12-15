use std::process::ExitCode;

use plumage_client_mcp::Relay;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match Relay::from_env().serve_stdio().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("plumage-relay: {error}");
            ExitCode::FAILURE
        }
    }
}
