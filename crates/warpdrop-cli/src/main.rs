mod browse_cmd;
mod cli;
mod commands;

use anyhow::Result;
use clap::Parser;

use cli::Cli;
use commands::execute;

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    execute(cli.command).await
}
