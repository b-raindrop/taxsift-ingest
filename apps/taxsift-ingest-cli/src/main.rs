use clap::Parser;

#[derive(Parser)]
#[command(name = "taxsift-ingest", version)]
struct Cli {}

fn main() {
    Cli::parse();
}
