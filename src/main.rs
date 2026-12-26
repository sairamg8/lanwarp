use anyhow::Result;
use clap::Parser;
use warpdrop::cli::Cli;
use warpdrop::commands::execute;

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    execute(cli.command).await
}
