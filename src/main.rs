use fourdt_core::Error;
#[macro_use]
mod checks;
mod cli;
mod mcp;
#[cfg(feature = "web")]
mod web;

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    cli::main().await.into()
}
