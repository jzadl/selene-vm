//! Run a scripted integration scenario against the `selene-vm` binary.

use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(name = "selene-testkit", about = "Run a scripted selene-vm integration scenario")]
struct Args {
    #[arg(long)]
    scenario: PathBuf,
    /// Path to the selene-vm binary (defaults to `target/debug/selene-vm`).
    #[arg(long, default_value = "target/debug/selene-vm")]
    selene_vm: PathBuf,
    /// Working directory for the scenario (defaults to the current directory).
    #[arg(long, default_value = ".")]
    workdir: PathBuf,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let scenario = selene_testkit::load_scenario(&args.scenario)?;
    let results = selene_testkit::run_scenario(&scenario, &args.selene_vm, &args.workdir)?;
    print!("{}", selene_testkit::report_text(&scenario, &results));
    if results.iter().all(|r| r.passed) { Ok(()) } else { anyhow::bail!("scenario had failing steps") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_accepts_a_scenario_path() {
        let args = Args::try_parse_from(["selene-testkit", "--scenario", "phase1.toml"]).unwrap();
        assert_eq!(args.scenario, PathBuf::from("phase1.toml"));
        assert_eq!(args.workdir, PathBuf::from("."));
    }
}
