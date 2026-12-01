//! CLI for the QEMU-friendly DTS transformation. Fails closed without a DTS
//! or a boot.img (and without `dtc` for the boot.img path).

use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(name = "selene-dt-trim", about = "Trim a selene DTS into a QEMU-friendly DTS (fails closed without source data)")]
struct Args {
    /// Real selene DTS (or `dtc -I dtb -O dts` output).
    #[arg(long)]
    dts: Option<PathBuf>,
    /// Stock boot.img whose DTB should be decompiled with `dtc`.
    #[arg(long)]
    bootimg: Option<PathBuf>,
    /// Output DTS path.
    #[arg(long, default_value = "selene-qemu.dts")]
    out: PathBuf,
    /// Node action report path.
    #[arg(long, default_value = "selene-dt-trim-report.txt")]
    report: PathBuf,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let result = selene_dt::trim_from_files(args.dts.as_deref(), args.bootimg.as_deref())?;
    if let Some(parent) = args.out.parent() { std::fs::create_dir_all(parent)?; }
    if let Some(parent) = args.report.parent() { std::fs::create_dir_all(parent)?; }
    std::fs::write(&args.out, &result.dts)?;
    std::fs::write(&args.report, selene_dt::report_text(&result))?;
    println!("Wrote {} ({} node actions) and {}", args.out.display(), result.report.len(), args.report.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_requires_explicit_source() {
        let args = Args::try_parse_from(["selene-dt-trim"]).unwrap();
        assert!(args.dts.is_none());
        assert!(args.bootimg.is_none());
    }
}
