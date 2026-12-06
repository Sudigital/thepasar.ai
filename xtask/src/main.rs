use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "xtask", about = "Long Tail Desk demo tasks")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Print the curl commands that seed the watchlist.
    Seed { address: String },
    /// Print the curl command that runs the desk on a token.
    Demo { address: String },
    /// Print the health check command.
    Health,
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Seed { address } => println!(
            "curl -s -X POST http://localhost:3100/watchlist -H \"authorization: Bearer $PRIVY_TOKEN\" -H 'content-type: application/json' -d '{{\"address\":\"{address}\"}}' | jq"
        ),
        Command::Demo { address } => println!(
            "curl -s -X POST http://localhost:3100/run -H \"authorization: Bearer $PRIVY_TOKEN\" -H 'content-type: application/json' -d '{{\"address\":\"{address}\"}}' | jq"
        ),
        Command::Health => println!("curl -s http://localhost:3100/health | jq"),
    }
    Ok(())
}
