//! Generate the memory-map part of a profile from a real selene DTS.
//!
//! Fails closed when no DTS is supplied or when the DTS has no `reg` data.

use anyhow::{bail, Result};
use clap::Parser;
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    name = "selene-dt-to-toml",
    about = "Generate the device memory map TOML from a selene DTS (fails closed without one)"
)]
struct Args {
    /// Path to a real selene DTS (or `dtc -I dtb -O dts` output).
    #[arg(long)]
    dts: Option<PathBuf>,
    /// Profile to update.
    #[arg(long, default_value = "selene.toml")]
    profile: PathBuf,
    /// Output path (may equal --profile).
    #[arg(long, default_value = "selene.toml")]
    out: PathBuf,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let dts = match args.dts {
        Some(p) => p,
        None => bail!(
            "TODO(verify): no --dts supplied. Failing closed. The attached repo has no DTS/DTB; supply the selene DTS (or `dtc -I dtb -O dts` output), a scatter file, or boot.img. No memory addresses will be guessed."
        ),
    };
    let memory_map = selene_profile::build_memory_map(&dts)?;
    let mut profile = selene_profile::Profile::load(&args.profile)?;
    profile.memory_map = memory_map;
    profile.save(&args.out)?;
    println!(
        "Wrote {} memory-map regions from {} into {}",
        profile.memory_map.regions.len(),
        dts.display(),
        args.out.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_leaves_dts_absent_unless_supplied() {
        let args = Args::try_parse_from(["selene-dt-to-toml"]).unwrap();
        assert!(args.dts.is_none());
        let args = Args::try_parse_from(["selene-dt-to-toml", "--dts", "board.dts"]).unwrap();
        assert_eq!(args.dts, Some(PathBuf::from("board.dts")));
    }
}
