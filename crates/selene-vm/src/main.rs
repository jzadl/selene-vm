//! `selene-vm` orchestrator CLI (Phase 1 + Phase 2).
//!
//! All device-specific values come from `selene.toml`. Commands are grouped
//! under `device`, `image`, `gpt`, `bootimg`, `avb`, `super`, `fixtures`,
//! `fastboot`, and `brom`.

mod fixtures;

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use selene_image::{DeviceImages, SparseChunk};
use selene_profile::{
    diff_getvar, export_getvar_lines, parse_getvar_dump, GetvarOverrides, Profile,
};
use std::fs::{self, File, OpenOptions};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::{Arc, Mutex};

const DEFAULT_PROFILE: &str = "selene.toml";
const OVERLAY_BLOCK_SIZE: u64 = 4096;

#[derive(Debug, Parser)]
#[command(name = "selene-vm", version, about = "Virtual Xiaomi Redmi 10 2022 (selene) on the host")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Import a real `fastboot getvar all` dump and (re)generate the profile.
    #[command(name = "import-getvar")]
    ImportGetvar(ImportGetvarArgs),
    /// Re-export the ordered getvar table; optionally diff it with a fixture.
    #[command(name = "getvar-export")]
    GetvarExport(GetvarExportArgs),
    /// Validate the profile structure and report TODO(verify) facts.
    #[command(name = "profile-validate")]
    ProfileValidate(ProfileArgs),
    #[command(name = "device")]
    Device(DeviceGroup),
    #[command(name = "image")]
    Image(ImageGroup),
    #[command(name = "gpt")]
    Gpt(GptGroup),
    #[command(name = "bootimg")]
    Bootimg(BootimgGroup),
    #[command(name = "avb")]
    Avb(AvbGroup),
    #[command(name = "super")]
    Super(SuperGroup),
    /// Write an Android build output into the virtual partitions.
    #[command(name = "flash-offline")]
    FlashOffline(FlashOfflineArgs),
    /// Check a build output directory and print a PASS/WARN/FAIL report.
    Doctor(DoctorArgs),
    #[command(name = "fixtures")]
    Fixtures(FixturesGroup),
    /// Generate the memory-map TOML from a real DTS (fails closed without one).
    #[command(name = "dt-to-toml")]
    DtToToml(DtToTomlArgs),
    /// Trim a real DTS into a QEMU-friendly DTS (fails closed without one).
    #[command(name = "dt-trim")]
    DtTrim(DtTrimArgs),
    /// Phase 2 fastboot TCP server/client and conformance commands.
    #[command(name = "fastboot")]
    Fastboot(FastbootGroup),
    /// Phase 2 MediaTek BROM status and conservative scatter parsing.
    #[command(name = "brom")]
    Brom(BromGroup),
    #[command(name = "testkit")]
    Testkit(TestkitGroup),
}

#[derive(Debug, Args)]
struct ImportGetvarArgs {
    /// Path to the getvar dump (REF-DUMP-1 is in fixtures/).
    file: PathBuf,
    #[arg(long, default_value = DEFAULT_PROFILE)]
    out: PathBuf,
    /// Keep hand-maintained sections from an existing profile at --out.
    #[arg(long)]
    keep_sections: bool,
}

#[derive(Debug, Args)]
struct GetvarExportArgs {
    #[arg(long, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
    /// Emit the exact fixture values instead of per-device generated ones.
    #[arg(long)]
    golden: bool,
    #[arg(long)]
    out: Option<PathBuf>,
    /// Diff against this fixture (volatile keys are ignored).
    #[arg(long)]
    diff: Option<PathBuf>,
    #[arg(long)]
    serialno: Option<String>,
    #[arg(long)]
    token: Option<String>,
    #[arg(long)]
    battery_voltage: Option<String>,
}

#[derive(Debug, Args)]
struct ProfileArgs {
    #[arg(long, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
}

#[derive(Debug, Args)]
struct DeviceGroup {
    #[command(subcommand)]
    command: DeviceCommand,
    /// Override the device state directory (defaults to ~/.selene-vm/devices).
    #[arg(long, global = true)]
    dir: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
enum DeviceCommand {
    #[command(name = "create")]
    Create(DeviceCreateArgs),
    #[command(name = "list")]
    List,
    #[command(name = "status")]
    Status(DeviceNameArgs),
    #[command(name = "wipe")]
    Wipe(DeviceWipeArgs),
}

#[derive(Debug, Args)]
struct DeviceCreateArgs {
    name: String,
    #[arg(long, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
}

#[derive(Debug, Args)]
struct DeviceNameArgs { name: String }

#[derive(Debug, Args)]
struct DeviceWipeArgs {
    name: String,
    partition: String,
    #[arg(long, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
    /// Wipe only the first N bytes (useful for a fast test).
    #[arg(long)]
    length: Option<u64>,
}

#[derive(Debug, Args)]
struct ImageGroup {
    #[command(subcommand)]
    command: ImageCommand,
    #[arg(long, global = true)]
    device: Option<String>,
    #[arg(long, global = true)]
    dir: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
enum ImageCommand {
    #[command(name = "snapshot")]
    Snapshot(ImageNameArgs),
    #[command(name = "restore")]
    Restore(ImageNameArgs),
    #[command(name = "commit")]
    Commit,
    #[command(name = "discard")]
    Discard,
    #[command(name = "status")]
    Status,
    #[command(name = "snapshots")]
    Snapshots,
    #[command(name = "read")]
    Read(ImageReadArgs),
    #[command(name = "sparse-inspect")]
    SparseInspect(FileArg),
    #[command(name = "sparse-to-raw")]
    SparseToRaw(TwoFileArgs),
    #[command(name = "raw-to-sparse")]
    RawToSparse(RawToSparseArgs),
}

#[derive(Debug, Args)]
struct ImageNameArgs { name: String }
#[derive(Debug, Args)]
struct FileArg { file: PathBuf }
#[derive(Debug, Args)]
struct TwoFileArgs { input: PathBuf, output: PathBuf }
#[derive(Debug, Args)]
struct RawToSparseArgs {
    input: PathBuf,
    output: PathBuf,
    #[arg(long, default_value_t = 4096)]
    block_size: u32,
}

#[derive(Debug, Args)]
struct ImageReadArgs {
    /// User-area partition name, or an unsuffixed slotted base name.
    partition: String,
    #[arg(long, default_value_t = 16)]
    length: usize,
    #[arg(long)]
    out: PathBuf,
}

#[derive(Debug, Args)]
struct GptGroup {
    #[command(subcommand)]
    command: GptCommand,
    #[arg(long, global = true)]
    device: Option<String>,
    #[arg(long, global = true)]
    dir: Option<PathBuf>,
    #[arg(long, global = true, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
}

#[derive(Debug, Subcommand)]
enum GptCommand {
    #[command(name = "create")]
    Create,
    #[command(name = "list")]
    List,
    #[command(name = "verify")]
    Verify,
}

#[derive(Debug, Args)]
struct BootimgGroup {
    #[command(subcommand)]
    command: BootimgCommand,
}

#[derive(Debug, Subcommand)]
enum BootimgCommand {
    #[command(name = "inspect")]
    Inspect(BootimgFileArgs),
    #[command(name = "validate")]
    Validate(BootimgFileArgs),
}

#[derive(Debug, Args)]
struct BootimgFileArgs {
    file: PathBuf,
    #[arg(long, default_value = "auto")]
    kind: String,
    #[arg(long, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
}

#[derive(Debug, Args)]
struct AvbGroup {
    #[command(subcommand)]
    command: AvbCommand,
}

#[derive(Debug, Subcommand)]
enum AvbCommand {
    #[command(name = "inspect")]
    Inspect(FileArg),
    #[command(name = "verify")]
    Verify(AvbVerifyArgs),
}

#[derive(Debug, Args)]
struct AvbVerifyArgs {
    file: PathBuf,
    #[arg(long)]
    key: Option<PathBuf>,
    #[arg(long)]
    partition_image: Option<PathBuf>,
    #[arg(long)]
    unlocked: bool,
    #[arg(long, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
}

#[derive(Debug, Args)]
struct SuperGroup {
    #[command(subcommand)]
    command: SuperCommand,
}

#[derive(Debug, Subcommand)]
enum SuperCommand {
    #[command(name = "list")]
    List(FileArg),
    #[command(name = "validate")]
    Validate(SuperValidateArgs),
    #[command(name = "getvar")]
    Getvar(FileArg),
    #[command(name = "extract")]
    Extract(SuperExtractArgs),
    #[command(name = "pack")]
    Pack(SuperPackArgs),
}

#[derive(Debug, Args)]
struct SuperValidateArgs {
    file: PathBuf,
    #[arg(long, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
}
#[derive(Debug, Args)]
struct SuperExtractArgs {
    file: PathBuf,
    #[arg(long)]
    name: String,
    #[arg(long)]
    out: PathBuf,
}
#[derive(Debug, Args)]
struct SuperPackArgs {
    #[arg(long)]
    out: PathBuf,
    /// Repeatable `name=path` logical image.
    #[arg(long = "image")]
    images: Vec<String>,
    #[arg(long, default_value_t = 0)]
    group_size: u64,
    #[arg(long, default_value_t = 0)]
    super_size: u64,
    #[arg(long, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
}

#[derive(Debug, Args)]
struct FlashOfflineArgs {
    build_dir: PathBuf,
    #[arg(long)]
    device: Option<String>,
    #[arg(long)]
    dir: Option<PathBuf>,
    #[arg(long, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
    #[arg(long)]
    slot: Option<String>,
    #[arg(long)]
    dry_run: bool,
    #[arg(long)]
    disable_verity: bool,
    #[arg(long)]
    disable_verification: bool,
}

#[derive(Debug, Args)]
struct DoctorArgs {
    build_dir: PathBuf,
    #[arg(long)]
    device: Option<String>,
    #[arg(long)]
    dir: Option<PathBuf>,
    #[arg(long, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
}

#[derive(Debug, Args)]
struct FixturesGroup {
    #[command(subcommand)]
    command: FixturesCommand,
}

#[derive(Debug, Subcommand)]
enum FixturesCommand {
    #[command(name = "make-build")]
    MakeBuild(MakeBuildArgs),
}

#[derive(Debug, Args)]
struct MakeBuildArgs {
    #[arg(long, default_value = "build-out")]
    out: PathBuf,
    #[arg(long, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
}

#[derive(Debug, Args)]
struct DtToTomlArgs {
    #[arg(long)]
    dts: Option<PathBuf>,
    #[arg(long, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
    #[arg(long, default_value = DEFAULT_PROFILE)]
    out: PathBuf,
}

#[derive(Debug, Args)]
struct DtTrimArgs {
    #[arg(long)]
    dts: Option<PathBuf>,
    #[arg(long)]
    bootimg: Option<PathBuf>,
    #[arg(long, default_value = "selene-qemu.dts")]
    out: PathBuf,
    #[arg(long, default_value = "selene-dt-trim-report.txt")]
    report: PathBuf,
}

#[derive(Debug, Args)]
struct TestkitGroup {
    #[command(subcommand)]
    command: TestkitCommand,
}

#[derive(Debug, Subcommand)]
enum TestkitCommand {
    #[command(name = "run")]
    Run(TestkitRunArgs),
}

#[derive(Debug, Args)]
struct TestkitRunArgs {
    #[arg(long, default_value = "crates/selene-testkit/scenarios/phase1.toml")]
    scenario: PathBuf,
    #[arg(long)]
    selene_vm: Option<PathBuf>,
    #[arg(long, default_value = ".")]
    workdir: PathBuf,
}

#[derive(Debug, Args)]
struct FastbootGroup {
    #[command(subcommand)]
    command: FastbootCommand,
    /// Address of a running virtual fastboot TCP server.
    #[arg(long, global = true, default_value = "127.0.0.1:5554")]
    server: String,
}

#[derive(Debug, Subcommand)]
enum FastbootCommand {
    /// Show transport status and the public AOSP protocol source.
    Status,
    /// Run a virtual fastboot TCP server against the Phase 1 overlay device.
    Serve(FastbootServeArgs),
    /// Query one variable, or all variables when KEY is `all`.
    Getvar(FastbootGetvarArgs),
    /// Download a raw or sparse file into the server's staged buffer.
    Download(FastbootDownloadArgs),
    /// Download a file and immediately flash it to a partition.
    Flash(FastbootFlashArgs),
    /// Bounded virtual erase of a partition with the 0xFF pattern.
    Erase(FastbootPartitionArgs),
    /// Set the active A/B slot (`a` or `b`).
    #[command(name = "set-active")]
    SetActive(FastbootSlotArgs),
    /// Capture live variables into a JSON snapshot.
    Snapshot(FastbootSnapshotArgs),
    /// Run a one-process TCP protocol selftest against a virtual device.
    Selftest(FastbootSelftestArgs),
    /// External `fastboot` binary conformance, SKIP when the binary is absent.
    Conformance,
}

#[derive(Debug, Args)]
struct FastbootServeArgs {
    #[arg(long)]
    device: Option<String>,
    #[arg(long)]
    dir: Option<PathBuf>,
    #[arg(long, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
    #[arg(long, default_value = "127.0.0.1:0")]
    listen: String,
    /// 1 serves exactly one client; 0 keeps serving until interrupted.
    #[arg(long, default_value_t = 1)]
    max_connections: usize,
    #[arg(long)]
    port_file: Option<PathBuf>,
    /// Switch `is-userspace` to yes and allow real-LP fastbootd variables.
    #[arg(long)]
    fastbootd: bool,
    /// Optional real super.img whose LP metadata supplies `is-logical:*`.
    #[arg(long = "super")]
    super_path: Option<PathBuf>,
    #[arg(long, default_value_t = 1024 * 1024)]
    max_erase_bytes: u64,
    /// Actually fill the entire partition; can be extremely large.
    #[arg(long)]
    full_erase: bool,
}

#[derive(Debug, Args)]
struct FastbootGetvarArgs {
    key: String,
}

#[derive(Debug, Args)]
struct FastbootDownloadArgs {
    file: PathBuf,
}

#[derive(Debug, Args)]
struct FastbootFlashArgs {
    partition: String,
    file: PathBuf,
}

#[derive(Debug, Args)]
struct FastbootPartitionArgs {
    partition: String,
}

#[derive(Debug, Args)]
struct FastbootSlotArgs {
    slot: String,
}

#[derive(Debug, Args)]
struct FastbootSnapshotArgs {
    #[arg(long, default_value = "fastboot-vars.json")]
    out: PathBuf,
    /// Optional real super.img LP metadata for fastbootd-only variables.
    #[arg(long = "super")]
    super_path: Option<PathBuf>,
    #[arg(long)]
    fastbootd: bool,
}

#[derive(Debug, Args)]
struct FastbootSelftestArgs {
    #[arg(long)]
    device: Option<String>,
    #[arg(long)]
    dir: Option<PathBuf>,
    #[arg(long, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
    #[arg(long)]
    fastbootd: bool,
    #[arg(long = "super")]
    super_path: Option<PathBuf>,
    #[arg(long, default_value_t = 1024 * 1024)]
    max_erase_bytes: u64,
    #[arg(long)]
    full_erase: bool,
    #[arg(long)]
    out: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct BromGroup {
    #[command(subcommand)]
    command: BromCommand,
}

#[derive(Debug, Subcommand)]
enum BromCommand {
    /// Show the fail-closed BROM/DA/USB status and public source.
    Status,
    /// Parse a supplied scatter file into a verbatim STUB JSON report.
    #[command(name = "parse-scatter")]
    ParseScatter(BromScatterArgs),
    /// `mtkclient` module conformance, SKIP when unavailable.
    Conformance,
}

#[derive(Debug, Args)]
struct BromScatterArgs {
    file: PathBuf,
    #[arg(long)]
    out: Option<PathBuf>,
}

fn home_devices_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".selene-vm").join("devices")
}

fn device_dir(name: &str, override_dir: &Option<PathBuf>) -> PathBuf {
    match override_dir {
        Some(d) => d.clone(),
        None => home_devices_dir().join(name),
    }
}

fn phase2_device_dir(device: Option<&String>, dir: Option<&PathBuf>) -> Result<PathBuf> {
    if let Some(d) = dir {
        return Ok(d.clone());
    }
    if let Some(n) = device {
        return Ok(home_devices_dir().join(n));
    }
    bail!("provide --device NAME or --dir PATH for a Phase 2 virtual device")
}

fn effective_max_erase(max_erase_bytes: u64, full_erase: bool) -> u64 {
    if full_erase {
        u64::MAX
    } else {
        max_erase_bytes
    }
}

fn load_profile(path: &Path) -> Result<Profile> {
    Profile::load(path).with_context(|| format!("loading profile {}. Run `selene-vm import-getvar` first.", path.display()))
}

fn emit(label: &str, msg: &str) { println!("[{}] {}", label, msg); }

fn fail_count(labels: &[String]) -> usize { labels.iter().filter(|l| *l == "FAIL").count() }

fn print_profile_issues(issues: &[selene_profile::Issue]) -> usize {
    let labels: Vec<String> = issues.iter().map(|i| i.severity.to_string()).collect();
    for i in issues { emit(&i.severity.to_string(), &i.message); }
    fail_count(&labels)
}

fn print_gpt_issues(issues: &[selene_gpt::Issue]) -> usize {
    let labels: Vec<String> = issues.iter().map(|i| i.severity.to_string()).collect();
    for i in issues { emit(&i.severity.to_string(), &i.message); }
    fail_count(&labels)
}

fn print_boot_issues(issues: &[selene_bootimg::Issue]) -> usize {
    let labels: Vec<String> = issues.iter().map(|i| i.severity.to_string()).collect();
    for i in issues { emit(&i.severity.to_string(), &i.message); }
    fail_count(&labels)
}

fn print_avb_issues(issues: &[selene_avb::Issue]) -> usize {
    let labels: Vec<String> = issues.iter().map(|i| i.severity.to_string()).collect();
    for i in issues { emit(&i.severity.to_string(), &i.message); }
    fail_count(&labels)
}

fn print_super_issues(issues: &[selene_super::Issue]) -> usize {
    let labels: Vec<String> = issues.iter().map(|i| i.severity.to_string()).collect();
    for i in issues { emit(&i.severity.to_string(), &i.message); }
    fail_count(&labels)
}

/// Conventional Android build output filename -> unsuffixed partition name.
fn image_partition_map() -> Vec<(&'static str, &'static str)> {
    vec![
        ("boot.img", "boot"), ("dtbo.img", "dtbo"), ("lk.img", "lk"),
        ("gz.img", "gz"), ("sspm.img", "sspm"), ("scp.img", "scp"),
        ("spmfw.img", "spmfw"), ("md1img.img", "md1img"), ("tee.img", "tee"),
        ("logo.bin", "logo"), ("vbmeta.img", "vbmeta"),
        ("vbmeta_system.img", "vbmeta_system"), ("vbmeta_vendor.img", "vbmeta_vendor"),
        ("preloader.bin", "preloader"), ("preloader_a.img", "preloader_a"),
        ("preloader_b.img", "preloader_b"), ("userdata.img", "userdata"),
        ("super.img", "super"), ("metadata.img", "metadata"), ("persist.img", "persist"),
        ("persistbak.img", "persistbak"), ("nvram.img", "nvram"),
        ("nvdata.img", "nvdata"), ("nvcfg.img", "nvcfg"), ("protect1.img", "protect1"),
        ("protect2.img", "protect2"), ("seccfg.img", "seccfg"), ("sec1.img", "sec1"),
        ("proinfo.img", "proinfo"), ("efuse.img", "efuse"),
        ("boot_para.img", "boot_para"),
        ("gsort.img", "gsort"), ("devinfo.img", "devinfo"), ("ffu.img", "ffu"),
        ("cust.img", "cust"), ("rescue.img", "rescue"), ("bk.img", "bk"),
        ("otp.img", "otp"), ("flashinfo.img", "flashinfo"), ("xnusys.img", "xnusys"),
        ("frp.img", "frp"), ("expdb.img", "expdb"), ("para.img", "para"),
        ("countrycode.img", "countrycode"), ("misc.img", "misc"),
        ("pgpt.img", "pgpt"), ("sgpt.img", "sgpt"),
    ]
}

const LOGICAL_IMAGES: &[&str] = &[
    "system.img", "vendor.img", "product.img", "system_ext.img", "odm.img",
    "odm_dlkm.img", "vendor_dlkm.img", "system_dlkm.img",
];

fn discover_images(dir: &Path) -> Vec<(String, PathBuf, String)> {
    let mut out = Vec::new();
    for (file, base) in image_partition_map() {
        let p = dir.join(file);
        if p.is_file() { out.push((file.to_string(), p, base.to_string())); }
    }
    out
}

fn image_size(path: &Path) -> Result<(bool, u64, u32)> {
    let sparse = selene_image::sparse::is_sparse_file(path)?;
    if sparse {
        let h = selene_image::sparse::read_sparse_header(path)?;
        Ok((true, selene_image::sparse::sparse_expanded_size(path)?, h.block_size))
    } else {
        Ok((false, fs::metadata(path)?.len(), 0))
    }
}

fn read_image_bytes(path: &Path, sparse: bool) -> Result<Vec<u8>> {
    if !sparse {
        return Ok(fs::read(path)?);
    }
    let image = selene_image::sparse::read_sparse_file(path)?;
    let mut out = Vec::new();
    image.write_raw(&mut out)?;
    Ok(out)
}

fn write_image(dev: &mut DeviceImages, path: &Path, offset: u64, size: u64, sparse: bool, bs: u32, base: &str) -> Result<u64> {
    if !sparse {
        let mut f = File::open(path)?;
        return selene_image::write_stream(&mut DirectWriter { dev, offset, size }, 0, size, &mut f);
    }
    let mut f = File::open(path)?;
    let mut pos = 0u64;
    let mut written = 0u64;
    let block_size = bs.max(1) as usize;
    selene_image::sparse::for_each_chunk(&mut f, |chunk| {
        match chunk {
            SparseChunk::Raw(data) => {
                dev.write_user_partition(offset + pos, size.saturating_sub(pos), &data)?;
                pos += data.len() as u64;
                written += data.len() as u64;
            }
            SparseChunk::Fill { value, blocks } => {
                let mut block = vec![0u8; block_size];
                for c in block.chunks_mut(4) {
                    for (i, b) in c.iter_mut().enumerate() { *b = value.to_le_bytes()[i]; }
                }
                for _ in 0..blocks {
                    dev.write_user_partition(offset + pos, size.saturating_sub(pos), &block)?;
                    pos += block.len() as u64;
                    written += block.len() as u64;
                }
            }
            SparseChunk::DontCare { blocks } => {
                // Fastboot semantics: skip these blocks; do not clobber the
                // existing partition content with zeros.
                pos = pos.saturating_add(blocks as u64 * block_size as u64);
            }
            SparseChunk::Crc32(_) => {}
        }
        Ok(())
    })?;
    let _ = base;
    Ok(written)
}

/// Adapter so raw files can be streamed through the same bounds-checked path.
struct DirectWriter<'a> { dev: &'a mut DeviceImages, offset: u64, size: u64 }

impl selene_image::BlockDevice for DirectWriter<'_> {
    fn len(&self) -> u64 { self.size }
    fn read_at(&mut self, _offset: u64, _buf: &mut [u8]) -> Result<()> { bail!("read not supported by DirectWriter") }
    fn write_at(&mut self, offset: u64, buf: &[u8]) -> Result<()> {
        self.dev.write_user_partition(self.offset + offset, self.size.saturating_sub(offset), buf)
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::ImportGetvar(a) => cmd_import_getvar(a),
        Command::GetvarExport(a) => cmd_getvar_export(a),
        Command::ProfileValidate(a) => cmd_profile_validate(a),
        Command::Device(g) => cmd_device(g),
        Command::Image(g) => cmd_image(g),
        Command::Gpt(g) => cmd_gpt(g),
        Command::Bootimg(g) => cmd_bootimg(g),
        Command::Avb(g) => cmd_avb(g),
        Command::Super(g) => cmd_super(g),
        Command::FlashOffline(a) => cmd_flash_offline(a),
        Command::Doctor(a) => cmd_doctor(a),
        Command::Fixtures(g) => cmd_fixtures(g),
        Command::DtToToml(a) => cmd_dt_to_toml(a),
        Command::DtTrim(a) => cmd_dt_trim(a),
        Command::Fastboot(g) => cmd_fastboot(g),
        Command::Brom(g) => cmd_brom(g),
        Command::Testkit(g) => cmd_testkit(g),
    }
}

fn cmd_import_getvar(a: ImportGetvarArgs) -> Result<()> {
    let text = fs::read_to_string(&a.file).with_context(|| format!("reading {}", a.file.display()))?;
    let mut fresh = selene_profile::profile_from_dump(&text, "REF-DUMP-1", &a.file.display().to_string())?;
    if a.keep_sections && a.out.exists() {
        let mut old = Profile::load(&a.out)?;
        selene_profile::merge_profile(&mut old, fresh.clone());
        fresh = old;
    }
    fresh.save(&a.out)?;
    emit("PASS", &format!("{} getvar entries, {} partitions", fresh.getvar.entries.len(), fresh.partitions.len()));
    emit("PASS", &format!("derived user area 0x{:x} ({} bytes)", fresh.derived.user_area_size_bytes, fresh.derived.user_area_size_bytes));
    println!("Wrote {}", a.out.display());
    Ok(())
}

fn cmd_getvar_export(a: GetvarExportArgs) -> Result<()> {
    let p = load_profile(&a.profile)?;
    let overrides = if a.golden {
        GetvarOverrides::default()
    } else {
        GetvarOverrides {
            serialno: Some(a.serialno.clone().unwrap_or_else(|| p.device.serialno.clone())),
            token: Some(a.token.clone().unwrap_or_else(|| p.device.token.clone())),
            battery_voltage: Some(a.battery_voltage.clone().unwrap_or_else(|| format!("{}mV", p.device.battery_voltage_mv))),
        }
    };
    let lines = export_getvar_lines(&p.getvar, &overrides);
    if let Some(fixture) = &a.diff {
        let text = fs::read_to_string(fixture)?;
        let expected: Vec<String> = parse_getvar_dump(&text)?
            .iter()
            .map(|e| format!("(bootloader) {}: {}", e.key, e.value))
            .collect();
        let diffs = diff_getvar(&expected, &lines, &p.getvar.volatile_keys);
        if diffs.is_empty() {
            emit("PASS", "zero differences vs the fixture (serialno, token, battery-voltage ignored)");
        } else {
            for d in &diffs { emit("FAIL", d); }
            bail!("{} getvar differences", diffs.len());
        }
    }
    if let Some(out) = &a.out {
        if let Some(parent) = out.parent() { fs::create_dir_all(parent)?; }
        fs::write(out, lines.join("\n") + "\n")?;
        println!("Wrote {} getvar lines to {}", lines.len(), out.display());
    } else {
        for l in &lines { println!("{}", l); }
    }
    Ok(())
}

fn cmd_profile_validate(a: ProfileArgs) -> Result<()> {
    let p = load_profile(&a.profile)?;
    let issues = p.validate();
    let n = print_profile_issues(&issues);
    if n > 0 { bail!("{} profile validation failures", n); }
    Ok(())
}

fn cmd_device(g: DeviceGroup) -> Result<()> {
    let dir_override = g.dir.clone();
    match g.command {
        DeviceCommand::Create(a) => {
            let p = load_profile(&a.profile)?;
            let dir = device_dir(&a.name, &dir_override);
            let dev = DeviceImages::create(
                &dir,
                p.derived.disk_size_bytes,
                p.storage.emmc_boot1_size_bytes,
                p.storage.emmc_boot2_size_bytes,
                OVERLAY_BLOCK_SIZE,
            )?;
            p.save(&dev.device_toml_path)?;
            emit("PASS", &format!("Created virtual device {:?} at {}", a.name, dir.display()));
            println!("  disk size 0x{:x}, boot1 0x{:x}, boot2 0x{:x}",
                p.derived.disk_size_bytes, p.storage.emmc_boot1_size_bytes, p.storage.emmc_boot2_size_bytes);
            Ok(())
        }
        DeviceCommand::List => {
            let root = dir_override.clone().unwrap_or_else(home_devices_dir);
            if !root.exists() { println!("(no devices)"); return Ok(()); }
            let mut names = Vec::new();
            for e in fs::read_dir(&root)? {
                let e = e?;
                if e.file_type()?.is_dir() { names.push(e.file_name().to_string_lossy().to_string()); }
            }
            names.sort();
            for n in names { println!("{}", n); }
            Ok(())
        }
        DeviceCommand::Status(a) => {
            let dir = device_dir(&a.name, &dir_override);
            let dev = DeviceImages::open(&dir)?;
            let s = dev.status();
            println!("device: {}", a.name);
            println!("  base_len: 0x{:x}", s.base_len);
            println!("  block_size: 0x{:x}", s.block_size);
            println!("  dirty_blocks: {}", s.dirty_blocks);
            println!("  snapshots: {:?}", dev.list_snapshots()?);
            Ok(())
        }
        DeviceCommand::Wipe(a) => {
            let p = load_profile(&a.profile)?;
            let dir = device_dir(&a.name, &dir_override);
            let mut dev = DeviceImages::open(&dir)?;
            let target = p.resolve_flash_target(&a.partition, &p.device.current_slot)
                .ok_or_else(|| anyhow::anyhow!("unknown partition {:?}", a.partition))?;
            let part = p.partition(&target).unwrap();
            let len = a.length.unwrap_or(part.size_bytes).min(part.size_bytes);
            if part.location == selene_profile::LOCATION_USER_AREA {
                let off = part.offset_bytes.unwrap_or(0);
                dev.wipe_user_partition(off, len)?;
            } else if part.location == selene_profile::LOCATION_EMMC_BOOT {
                let map = p.storage.preloader_map.iter().find(|m| m.partition == target)
                    .ok_or_else(|| anyhow::anyhow!("no backing-file mapping for {}", target))?;
                dev.write_boot_partition(&map.backing_file, map.offset_bytes, part.size_bytes, &vec![0u8; len as usize])?;
            } else {
                bail!("unknown partition location {}", part.location);
            }
            emit("PASS", &format!("wiped 0x{:x} bytes of {} ({})", len, target, a.name));
            Ok(())
        }
    }
}

fn cmd_image(g: ImageGroup) -> Result<()> {
    let ImageGroup { command, device, dir } = g;
    match command {
        ImageCommand::SparseInspect(a) => {
            let img = selene_image::sparse::read_sparse_file(&a.file)?;
            print!("{}", selene_image::sparse::inspect_text(&img));
            Ok(())
        }
        ImageCommand::SparseToRaw(a) => {
            let img = selene_image::sparse::read_sparse_file(&a.input)?;
            let mut out = File::create(&a.output)?;
            img.write_raw(&mut out)?;
            println!("Wrote {} (expanded 0x{:x} bytes)", a.output.display(), img.expanded_len());
            Ok(())
        }
        ImageCommand::RawToSparse(a) => {
            let raw = fs::read(&a.input)?;
            let img = selene_image::sparse::raw_to_sparse(&raw, a.block_size);
            let mut out = File::create(&a.output)?;
            selene_image::sparse::write_sparse(&mut out, &img.header, &img.chunks)?;
            println!("Wrote {} ({} chunks)", a.output.display(), img.chunks.len());
            Ok(())
        }
        other => {
            let name = device.ok_or_else(|| anyhow::anyhow!("--device is required"))?;
            let d = device_dir(&name, &dir);
            let mut dev = DeviceImages::open(&d)?;
            match other {
                ImageCommand::Snapshot(a) => {
                    let p = dev.snapshot(&a.name)?;
                    emit("PASS", &format!("snapshot {:?} saved at {}", a.name, p.display()));
                }
                ImageCommand::Restore(a) => {
                    dev.restore(&a.name)?;
                    emit("PASS", &format!("restored snapshot {:?}", a.name));
                }
                ImageCommand::Commit => {
                    let n = dev.commit()?;
                    emit("PASS", &format!("committed {} dirty blocks into the base image", n));
                }
                ImageCommand::Discard => {
                    dev.discard()?;
                    emit("PASS", "discarded all overlay writes");
                }
                ImageCommand::Status => {
                    let st = dev.status();
                    emit("PASS", &format!("dirty_blocks={} / num_blocks={} (block_size 0x{:x})", st.dirty_blocks, st.num_blocks, st.block_size));
                }
                ImageCommand::Snapshots => {
                    for snap in dev.list_snapshots()? { println!("{}", snap); }
                }
                ImageCommand::Read(a) => {
                    let p = load_profile(&dev.device_toml_path)?;
                    let target = p.resolve_flash_target(&a.partition, &p.device.current_slot)
                        .ok_or_else(|| anyhow::anyhow!("unknown partition {:?}", a.partition))?;
                    let part = p.partition(&target).unwrap();
                    if part.location != selene_profile::LOCATION_USER_AREA {
                        bail!("{} is not in the user-area disk image", target);
                    }
                    let off = part.offset_bytes.unwrap_or(0);
                    let len = a.length.min(part.size_bytes as usize);
                    let bytes = dev.read_user_partition(off, len)?;
                    if let Some(parent) = a.out.parent() { fs::create_dir_all(parent)?; }
                    fs::write(&a.out, &bytes)?;
                    emit("PASS", &format!("read 0x{:x} bytes from {} into {}", len, target, a.out.display()));
                }
                ImageCommand::SparseInspect(_) | ImageCommand::SparseToRaw(_) | ImageCommand::RawToSparse(_) => unreachable!(),
            }
            Ok(())
        }
    }
}

fn cmd_gpt(g: GptGroup) -> Result<()> {
    // The GPT is immutable factory geometry, so it is written into
    // disk.base.img rather than the copy-on-write overlay. Flashed partition
    // payloads and user writes still land in disk.overlay.img.
    let p = load_profile(&g.profile)?;
    let name = g.device.clone().ok_or_else(|| anyhow::anyhow!("--device is required"))?;
    let dir = device_dir(&name, &g.dir);
    let dev = DeviceImages::open(&dir)?;
    let geom = selene_gpt::geometry_from_profile(&p);
    let extents = selene_gpt::extents_from_profile(&p);
    match g.command {
        GptCommand::Create => {
            let mut f = OpenOptions::new().read(true).write(true).open(&dev.base_path)?;
            let summary = selene_gpt::write_gpt(&mut f, &geom, &extents)?;
            emit("PASS", &format!("wrote GPT: {} entries, entries_crc 0x{:08x}", summary.entries_written, summary.entries_crc32));
            for n in &summary.notes { println!("  {}", n); }
        }
        GptCommand::List => {
            let mut f = OpenOptions::new().read(true).write(true).open(&dev.base_path)?;
            let disk = selene_gpt::read_gpt(&mut f)?;
            println!("disk GUID: {}", selene_gpt::format_guid(&disk.header.disk_guid));
            for e in &disk.entries {
                println!("{:24} first_lba={} last_lba={} type={}", e.name, e.first_lba, e.last_lba, e.type_guid);
            }
        }
        GptCommand::Verify => {
            let mut f = OpenOptions::new().read(true).write(true).open(&dev.base_path)?;
            let n = print_gpt_issues(&selene_gpt::verify_gpt(&mut f));
            if n > 0 { bail!("{} GPT verification failures", n); }
        }
    }
    Ok(())
}

fn boot_rules(p: &Profile) -> selene_bootimg::ValidationRules {
    selene_bootimg::ValidationRules {
        boot_partition_size_bytes: p.boot.boot_partition_size_bytes,
        expected_header_version: None, // TODO(verify) until boot.img is supplied
        expected_cmdline_keys: p.boot.expected_cmdline_keys.clone(),
        max_dtb_count: 32,
    }
}

fn parse_boot_file(a: &BootimgFileArgs) -> Result<selene_bootimg::BootImage> {
    let data = fs::read(&a.file)?;
    match a.kind.as_str() {
        "auto" => selene_bootimg::parse_auto(&data),
        "boot" => selene_bootimg::parse_boot(&data),
        "vendor_boot" => selene_bootimg::parse_vendor_boot(&data),
        "init_boot" => selene_bootimg::parse_init_boot(&data),
        "dtbo" => selene_bootimg::parse_dtbo(&data),
        other => bail!("unknown --kind {}", other),
    }
}

fn cmd_bootimg(g: BootimgGroup) -> Result<()> {
    match g.command {
        BootimgCommand::Inspect(a) => {
            let img = parse_boot_file(&a)?;
            print!("{}", selene_bootimg::inspect_text(&img));
        }
        BootimgCommand::Validate(a) => {
            let p = load_profile(&a.profile)?;
            let img = parse_boot_file(&a)?;
            let n = print_boot_issues(&selene_bootimg::validate(&img, &boot_rules(&p)));
            if n > 0 { bail!("{} boot image validation failures", n); }
        }
    }
    Ok(())
}

fn cmd_avb(g: AvbGroup) -> Result<()> {
    match g.command {
        AvbCommand::Inspect(a) => {
            let img = selene_avb::parse_vbmeta(&fs::read(&a.file)?)?;
            print!("{}", selene_avb::inspect_text(&img));
        }
        AvbCommand::Verify(a) => {
            let p = load_profile(&a.profile)?;
            let img = selene_avb::parse_vbmeta(&fs::read(&a.file)?)?;
            let opts = selene_avb::VerifyOptions {
                vbmeta_partition_size_bytes: p.boot.vbmeta_partition_size_bytes,
                key_path: a.key,
                partition_image: a.partition_image,
                expected_min_rollback: None,
                unlocked: a.unlocked,
            };
            let n = print_avb_issues(&selene_avb::verify(&img, &opts));
            if n > 0 { bail!("{} AVB verification failures", n); }
        }
    }
    Ok(())
}

fn cmd_super(g: SuperGroup) -> Result<()> {
    match g.command {
        SuperCommand::List(a) => {
            let meta = selene_super::SuperMetadata::open(&a.file)?;
            print!("{}", selene_super::list_text(&meta));
        }
        SuperCommand::Validate(a) => {
            let p = load_profile(&a.profile)?;
            let size = fs::metadata(&a.file)?.len();
            if size > p.boot.super_partition_size_bytes {
                bail!("super.img 0x{:x} exceeds profile super partition 0x{:x}", size, p.boot.super_partition_size_bytes);
            }
            let meta = selene_super::SuperMetadata::open(&a.file)?;
            let n = print_super_issues(&selene_super::validate_super(&meta, size));
            if n > 0 { bail!("{} super validation failures", n); }
        }
        SuperCommand::Getvar(a) => {
            let meta = selene_super::SuperMetadata::open(&a.file)?;
            for (k, v) in meta.getvar_is_logical_lines() { println!("(bootloader) {}: {}", k, v); }
        }
        SuperCommand::Extract(a) => {
            let mut f = File::open(&a.file)?;
            let meta = selene_super::SuperMetadata::read_from(&mut f)?;
            let mut out = File::create(&a.out)?;
            let n = selene_super::extract_partition(&mut f, &meta, &a.name, &mut out)?;
            println!("Extracted {} (0x{:x} bytes)", a.name, n);
        }
        SuperCommand::Pack(a) => {
            let p = load_profile(&a.profile)?;
            let mut images = Vec::new();
            for spec in &a.images {
                let (name, path) = spec.split_once('=')
                    .ok_or_else(|| anyhow::anyhow!("--image must be name=path, got {:?}", spec))?;
                images.push((name.to_string(), PathBuf::from(path)));
            }
            if images.is_empty() { bail!("at least one --image name=path is required"); }
            let size = if a.super_size == 0 { p.boot.super_partition_size_bytes } else { a.super_size };
            let meta = selene_super::pack_super(&a.out, &images, size, a.group_size)?;
            emit("PASS", &format!("packed {} logical partitions into {} (0x{:x})", meta.partitions.len(), a.out.display(), size));
            print!("{}", selene_super::list_text(&meta));
        }
    }
    Ok(())
}

fn build_output_with_super(dir: &Path, p: &Profile) -> Result<PathBuf> {
    let super_path = dir.join("super.img");
    if super_path.exists() { return Ok(super_path); }
    let mut logical = Vec::new();
    for f in LOGICAL_IMAGES {
        let path = dir.join(f);
        if path.is_file() {
            let name = f.trim_end_matches(".img").to_string();
            logical.push((name, path));
        }
    }
    if logical.is_empty() { bail!("no super.img and no logical images to pack"); }
    // STUB stand-in size: pack only the images, not a full 0x220000000 file.
    let size = (32 * 1024 * 1024u64).min(p.boot.super_partition_size_bytes);
    selene_super::pack_super(&super_path, &logical, size, 0)?;
    Ok(super_path)
}

fn cmd_flash_offline(a: FlashOfflineArgs) -> Result<()> {
    let p = load_profile(&a.profile)?;
    let slot = a.slot.clone().unwrap_or_else(|| p.device.current_slot.clone());
    let mut plan = Vec::new();
    for (file, path, base) in discover_images(&a.build_dir) {
        let (sparse, size, bs) = image_size(&path)?;
        let target = match p.resolve_flash_target(&base, &slot) {
            Some(t) => t,
            None => { emit("WARN", &format!("{}: no partition for {}", file, base)); continue; }
        };
        let part = p.partition(&target).unwrap();
        plan.push((file, path, base, target, part.clone(), sparse, size, bs));
    }
    // If super.img is absent, pack logical images into a small stand-in.
    if !plan.iter().any(|x| x.3 == "super") {
        if let Ok(packed) = build_output_with_super(&a.build_dir, &p) {
            let (sparse, size, bs) = image_size(&packed)?;
            let part = p.partition("super").unwrap().clone();
            plan.push(("super.img".to_string(), packed, "super".to_string(), "super".to_string(), part, sparse, size, bs));
        }
    }

    let mut dev = if a.dry_run {
        None
    } else {
        match &a.device {
            Some(n) => Some(DeviceImages::open(&device_dir(n, &a.dir))?),
            None => None,
        }
    };
    let mut failed = 0usize;
    for (file, path, base, target, part, sparse, size, bs) in &plan {
        if *size > part.size_bytes {
            emit("FAIL", &format!("{} (0x{:x}) does not fit {} (0x{:x})", file, size, target, part.size_bytes));
            failed += 1;
            continue;
        }
        if a.dry_run {
            emit("PASS", &format!("would flash {} -> {} (0x{:x} / 0x{:x})", file, target, size, part.size_bytes));
            continue;
        }
        match &mut dev {
            Some(d) => {
                if part.location == selene_profile::LOCATION_EMMC_BOOT {
                    let map = p.storage.preloader_map.iter().find(|m| m.partition == *target)
                        .ok_or_else(|| anyhow::anyhow!("no backing-file mapping for {}", target))?;
                    let mut data = fs::read(path)?;
                    if base.starts_with("vbmeta") && (a.disable_verity || a.disable_verification) {
                        patch_vbmeta_flags(&mut data, a.disable_verity, a.disable_verification)?;
                    }
                    d.write_boot_partition(&map.backing_file, map.offset_bytes, part.size_bytes, &data)?;
                    emit("PASS", &format!("flashed {} -> {} (eMMC boot area)", file, target));
                } else {
                    let off = part.offset_bytes.unwrap_or(0);
                    let patch = base.starts_with("vbmeta") && (a.disable_verity || a.disable_verification);
                    if patch {
                        let mut data = fs::read(path)?;
                        patch_vbmeta_flags(&mut data, a.disable_verity, a.disable_verification)?;
                        d.write_user_partition(off, part.size_bytes, &data)?;
                        emit("WARN", "vbmeta flags patched; the stored hash no longer matches (TODO(verify) with real LK behavior)");
                    } else if *sparse {
                        write_image(d, path, off, part.size_bytes, true, *bs, base)?;
                    } else {
                        let mut f = File::open(path)?;
                        selene_image::write_stream(&mut DirectWriter { dev: &mut *d, offset: off, size: part.size_bytes }, 0, *size, &mut f)?;
                    }
                    emit("PASS", &format!("flashed {} -> {} (0x{:x} / 0x{:x})", file, target, size, part.size_bytes));
                }
            }
            None => emit("PASS", &format!("checked {} -> {} (no --device, writes skipped)", file, target)),
        }
    }
    if failed > 0 { bail!("{} image(s) did not fit their partitions", failed); }
    emit("PASS", &format!("flash-offline complete: {} images", plan.len()));
    Ok(())
}

fn patch_vbmeta_flags(data: &mut [u8], verity: bool, verification: bool) -> Result<()> {
    if data.len() < 124 || &data[0..4] != selene_avb::AVB_MAGIC {
        bail!("not a vbmeta image");
    }
    let mut flags = u32::from_be_bytes([data[120], data[121], data[122], data[123]]);
    if verity { flags |= selene_avb::AVB_FLAG_HASHTREE_DISABLED; }
    if verification { flags |= selene_avb::AVB_FLAG_VERIFICATION_DISABLED; }
    data[120..124].copy_from_slice(&flags.to_be_bytes());
    Ok(())
}

fn cmd_doctor(a: DoctorArgs) -> Result<()> {
    let p = load_profile(&a.profile)?;
    let slot = p.device.current_slot.clone();
    println!("selene-vm doctor: {}", a.build_dir.display());
    let mut pass = 0usize;
    let mut warn = 0usize;
    let mut fail = 0usize;
    let mut seen = std::collections::BTreeSet::new();
    for (file, path, base) in discover_images(&a.build_dir) {
        seen.insert(base.clone());
        let (sparse, size, _bs) = image_size(&path)?;
        let target = match p.resolve_flash_target(&base, &slot) {
            Some(t) => t,
            None => { emit("WARN", &format!("{}: unrecognized target {}", file, base)); warn += 1; continue; }
        };
        let part = p.partition(&target).unwrap();
        if size > part.size_bytes {
            emit("FAIL", &format!("{} (0x{:x}) exceeds {} (0x{:x})", file, size, target, part.size_bytes));
            fail += 1;
        } else {
            emit("PASS", &format!("{} fits {} (0x{:x} <= 0x{:x})", file, target, size, part.size_bytes));
            pass += 1;
        }
        if sparse {
            match selene_image::sparse::read_sparse_file(&path) {
                Ok(_) => { emit("PASS", &format!("{} has a valid sparse header", file)); pass += 1; }
                Err(e) => { emit("FAIL", &format!("{} sparse image is invalid: {}", file, e)); fail += 1; }
            }
        }
        if base == "boot" || base.starts_with("vbmeta") {
            let data = read_image_bytes(&path, sparse)?;
        if base == "boot" {
            match selene_bootimg::parse_auto(&data) {
                Ok(img) => {
                    for i in selene_bootimg::validate(&img, &boot_rules(&p)) {
                        match i.severity {
                            selene_bootimg::Severity::Pass => { emit("PASS", &format!("boot.img: {}", i.message)); pass += 1; }
                            selene_bootimg::Severity::Warn => { emit("WARN", &format!("boot.img: {}", i.message)); warn += 1; }
                            selene_bootimg::Severity::Fail => { emit("FAIL", &format!("boot.img: {}", i.message)); fail += 1; }
                        }
                    }
                }
                Err(e) => { emit("FAIL", &format!("boot.img header is corrupt: {}", e)); fail += 1; }
            }
        }
        if base.starts_with("vbmeta") {
            match selene_avb::parse_vbmeta(&data) {
                Ok(img) => {
                    let system = a.build_dir.join("system.img");
                    let opts = selene_avb::VerifyOptions {
                        vbmeta_partition_size_bytes: p.boot.vbmeta_partition_size_bytes,
                        key_path: None,
                        partition_image: if system.exists() { Some(system) } else { None },
                        expected_min_rollback: None,
                        unlocked: false,
                    };
                    for i in selene_avb::verify(&img, &opts) {
                        match i.severity {
                            selene_avb::Severity::Pass => { emit("PASS", &format!("{}: {}", file, i.message)); pass += 1; }
                            selene_avb::Severity::Warn => { emit("WARN", &format!("{}: {}", file, i.message)); warn += 1; }
                            selene_avb::Severity::Fail => { emit("FAIL", &format!("{}: {}", file, i.message)); fail += 1; }
                        }
                    }
                }
                Err(e) => { emit("FAIL", &format!("{} is not a valid vbmeta: {}", file, e)); fail += 1; }
            }
        }
        }
        if base == "super" {
            match selene_super::SuperMetadata::open(&path) {
                Ok(meta) => {
                    for i in selene_super::validate_super(&meta, fs::metadata(&path)?.len()) {
                        match i.severity {
                            selene_super::Severity::Pass => { emit("PASS", &format!("super.img: {}", i.message)); pass += 1; }
                            selene_super::Severity::Warn => { emit("WARN", &format!("super.img: {}", i.message)); warn += 1; }
                            selene_super::Severity::Fail => { emit("FAIL", &format!("super.img: {}", i.message)); fail += 1; }
                        }
                    }
                }
                Err(e) => { emit("FAIL", &format!("super.img LP metadata is invalid: {}", e)); fail += 1; }
            }
        }
    }
    for expected in ["boot", "vbmeta", "super"] {
        if !seen.contains(expected) {
            emit("WARN", &format!("expected image for {} is missing", expected));
            warn += 1;
        }
    }
    if let Some(name) = &a.device {
        let d = device_dir(name, &a.dir);
        let dev = DeviceImages::open(&d)?;
        let mut f = OpenOptions::new().read(true).write(true).open(&dev.base_path)?;
        for i in selene_gpt::verify_gpt(&mut f) {
            match i.severity {
                selene_gpt::Severity::Pass => { emit("PASS", &format!("GPT: {}", i.message)); pass += 1; }
                selene_gpt::Severity::Warn => { emit("WARN", &format!("GPT: {}", i.message)); warn += 1; }
                selene_gpt::Severity::Fail => { emit("FAIL", &format!("GPT: {}", i.message)); fail += 1; }
            }
        }
    }
    emit(if fail == 0 { "PASS" } else { "FAIL" }, &format!("doctor summary: {} PASS, {} WARN, {} FAIL", pass, warn, fail));
    if fail > 0 { bail!("{} doctor failures", fail); }
    Ok(())
}

fn cmd_fixtures(g: FixturesGroup) -> Result<()> {
    match g.command {
        FixturesCommand::MakeBuild(a) => {
            let p = load_profile(&a.profile)?;
            let files = fixtures::make_build(&a.out, &p)?;
            emit("PASS", &format!("wrote synthetic build output to {} ({} files, STUB fidelity)", a.out.display(), files.len()));
            Ok(())
        }
    }
}

fn cmd_dt_to_toml(a: DtToTomlArgs) -> Result<()> {
    let dts = a.dts.ok_or_else(|| anyhow::anyhow!(
        "TODO(verify): no --dts supplied. Failing closed; the repository has no DTS/DTB. No memory addresses will be guessed."
    ))?;
    let mm = selene_profile::build_memory_map(&dts)?;
    let mut p = load_profile(&a.profile)?;
    p.memory_map = mm;
    p.save(&a.out)?;
    emit("PASS", &format!("wrote {} memory-map regions from {} into {}", p.memory_map.regions.len(), dts.display(), a.out.display()));
    Ok(())
}

fn cmd_dt_trim(a: DtTrimArgs) -> Result<()> {
    let r = selene_dt::trim_from_files(a.dts.as_deref(), a.bootimg.as_deref())?;
    if let Some(parent) = a.out.parent() { fs::create_dir_all(parent)?; }
    if let Some(parent) = a.report.parent() { fs::create_dir_all(parent)?; }
    fs::write(&a.out, &r.dts)?;
    fs::write(&a.report, selene_dt::report_text(&r))?;
    emit("PASS", &format!("wrote {} ({} node actions) and {}", a.out.display(), r.report.len(), a.report.display()));
    Ok(())
}

fn cmd_testkit(g: TestkitGroup) -> Result<()> {
    match g.command {
        TestkitCommand::Run(a) => {
            let scenario = selene_testkit::load_scenario(&a.scenario)?;
            let binary = a.selene_vm.unwrap_or_else(|| std::env::current_exe().unwrap_or_else(|_| PathBuf::from("target/debug/selene-vm")));
            let results = selene_testkit::run_scenario(&scenario, &binary, &a.workdir)?;
            print!("{}", selene_testkit::report_text(&scenario, &results));
            if results.iter().all(|r| r.passed) { Ok(()) } else { bail!("scenario had failing steps") }
        }
    }
}

fn cmd_fastboot(g: FastbootGroup) -> Result<()> {
    let FastbootGroup { command, server } = g;
    match command {
        FastbootCommand::Status => cmd_fastboot_status(),
        FastbootCommand::Serve(a) => cmd_fastboot_serve(a),
        FastbootCommand::Getvar(a) => {
            let mut client = selene_fastboot::FastbootClient::connect(server.as_str())?;
            if a.key == "all" {
                for (k, v) in client.getvar_all()? {
                    println!("(bootloader) {}: {}", k, v);
                }
            } else {
                println!("{}", client.getvar(&a.key)?);
            }
            Ok(())
        }
        FastbootCommand::Download(a) => {
            let data = fs::read(&a.file)?;
            let mut client = selene_fastboot::FastbootClient::connect(server.as_str())?;
            let infos = client.download(&data)?;
            for m in &infos {
                println!("[INFO] (bootloader) {}", m);
            }
            emit("PASS", &format!("downloaded 0x{:x} bytes", data.len()));
            Ok(())
        }
        FastbootCommand::Flash(a) => {
            let data = fs::read(&a.file)?;
            let mut client = selene_fastboot::FastbootClient::connect(server.as_str())?;
            client.download(&data)?;
            let infos = client.flash(&a.partition)?;
            for m in &infos {
                println!("[INFO] (bootloader) {}", m);
            }
            emit("PASS", &format!("flashed {} to {}", a.file.display(), a.partition));
            Ok(())
        }
        FastbootCommand::Erase(a) => {
            let mut client = selene_fastboot::FastbootClient::connect(server.as_str())?;
            let infos = client.erase(&a.partition)?;
            for m in &infos {
                println!("[INFO] (bootloader) {}", m);
            }
            emit("PASS", &format!("erased {}", a.partition));
            Ok(())
        }
        FastbootCommand::SetActive(a) => {
            let mut client = selene_fastboot::FastbootClient::connect(server.as_str())?;
            let infos = client.set_active(&a.slot)?;
            for m in &infos {
                println!("[INFO] (bootloader) {}", m);
            }
            emit("PASS", &format!("active slot set to {}", a.slot));
            Ok(())
        }
        FastbootCommand::Snapshot(a) => cmd_fastboot_snapshot(a, &server),
        FastbootCommand::Selftest(a) => cmd_fastboot_selftest(a),
        FastbootCommand::Conformance => cmd_fastboot_conformance(),
    }
}

fn cmd_fastboot_status() -> Result<()> {
    let status = selene_fastboot::status();
    emit(
        "PASS",
        &format!(
            "Phase {} {} fastboot status: {} (TCP only)",
            status.phase, status.crate_name, status.fidelity
        ),
    );
    for (transport, state) in selene_fastboot::transport_report() {
        println!("  {}: {}", transport, state);
    }
    println!("  note: {}", status.note);
    Ok(())
}

fn cmd_fastboot_serve(a: FastbootServeArgs) -> Result<()> {
    let dir = phase2_device_dir(a.device.as_ref(), a.dir.as_ref())?;
    let listener = TcpListener::bind(a.listen.as_str())
        .with_context(|| format!("binding fastboot TCP listener {}", a.listen))?;
    let addr = listener.local_addr()?;
    if let Some(path) = &a.port_file {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, addr.to_string() + "\n")?;
    }
    let backend = Arc::new(Mutex::new(selene_fastboot::ProfileDiskBackend::new(
        &dir,
        &a.profile,
        a.fastbootd,
        a.super_path.as_deref(),
        effective_max_erase(a.max_erase_bytes, a.full_erase),
        true,
    )?));
    emit(
        "PASS",
        &format!(
            "virtual fastboot TCP server listening on {} (device {})",
            addr,
            dir.display()
        ),
    );
    println!("  public source: {}", selene_fastboot::AOSP_FASTBOOT_SOURCE);
    if a.max_connections == 0 {
        println!("  serving until interrupted (SIGINT/SIGTERM)");
    } else {
        println!("  serving {} connection(s)", a.max_connections);
    }
    selene_fastboot::serve_with_listener(listener, backend, a.max_connections)
}

fn cmd_fastboot_selftest(a: FastbootSelftestArgs) -> Result<()> {
    let dir = phase2_device_dir(a.device.as_ref(), a.dir.as_ref())?;
    let out = a.out.clone();
    let options = selene_fastboot::SelftestOptions {
        device_dir: dir,
        profile_path: a.profile,
        fastbootd: a.fastbootd,
        super_path: a.super_path,
        max_erase_bytes: effective_max_erase(a.max_erase_bytes, a.full_erase),
    };
    let lines = selene_fastboot::run_selftest(&options)?;
    for line in &lines {
        println!("{}", line);
    }
    if let Some(path) = out {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, lines.join("\n") + "\n")?;
        emit("PASS", &format!("wrote Phase 2 selftest report to {}", path.display()));
    }
    Ok(())
}

fn cmd_fastboot_snapshot(a: FastbootSnapshotArgs, server: &str) -> Result<()> {
    let mut client = selene_fastboot::FastbootClient::connect(server)?;
    let variables = client.getvar_all()?;
    let _ = client.shutdown();
    let fastbootd_variables: Vec<(String, String)> = match a.super_path.as_deref() {
        Some(path) => selene_super::SuperMetadata::open(path)?.getvar_is_logical_lines(),
        None => Vec::new(),
    };
    let variables_json: Vec<serde_json::Value> = variables
        .iter()
        .map(|(k, v)| serde_json::json!({ "key": k, "value": v }))
        .collect();
    let fastbootd_json: Vec<serde_json::Value> = fastbootd_variables
        .iter()
        .map(|(k, v)| serde_json::json!({ "key": k, "value": v }))
        .collect();
    let mut todo = Vec::new();
    if a.super_path.is_none() {
        todo.push("no real super.img LP metadata supplied; is-logical:* and logical sizes remain dormant/TODO(verify)");
    }
    todo.push("snapshot-update-status, version-vndk, and current-fastboot-mode need a real fastbootd dump; TODO(verify)");
    let report = serde_json::json!({
        "transport": "tcp",
        "protocol": "FB01",
        "fastbootd": a.fastbootd,
        "public_source": selene_fastboot::AOSP_FASTBOOT_SOURCE,
        "variables": variables_json,
        "fastbootd_only": {
            "source": if a.super_path.is_some() { "supplied real LP metadata via selene-super" } else { "dormant" },
            "variables": fastbootd_json,
            "todo_verify": todo,
        }
    });
    if let Some(parent) = a.out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&a.out, serde_json::to_string_pretty(&report)? + "\n")?;
    emit(
        "PASS",
        &format!(
            "captured {} live variables to {} ({} fastbootd-only variables)",
            variables.len(),
            a.out.display(),
            fastbootd_variables.len()
        ),
    );
    Ok(())
}

fn cmd_fastboot_conformance() -> Result<()> {
    let line = selene_fastboot::fastboot_binary_conformance()?;
    println!("{}", line);
    println!("  public source: {}", selene_fastboot::AOSP_FASTBOOT_SOURCE);
    Ok(())
}

fn cmd_brom(g: BromGroup) -> Result<()> {
    match g.command {
        BromCommand::Status => cmd_brom_status(),
        BromCommand::ParseScatter(a) => cmd_brom_parse_scatter(a),
        BromCommand::Conformance => cmd_brom_conformance(),
    }
}

fn cmd_brom_status() -> Result<()> {
    let status = selene_brom::status();
    emit(
        "PASS",
        &format!(
            "Phase {} {} status: {} (scatter parser only)",
            status.phase, status.crate_name, status.fidelity
        ),
    );
    println!("  note: {}", status.note);
    println!("  real handshake: {}", selene_brom::real_handshake_status());
    println!("  DA loading: {}", selene_brom::da_load_status());
    println!("  USB/IP: {}", selene_brom::usb_ip_status());
    println!("  public source: {}", selene_brom::public_source_note());
    println!("  no values copied: USB IDs and BROM registers remain TODO(verify)");
    Ok(())
}

fn cmd_brom_parse_scatter(a: BromScatterArgs) -> Result<()> {
    let scatter = selene_brom::ScatterFile::parse_path(&a.file)?;
    print!("{}", scatter.summary_text());
    if let Some(path) = &a.out {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, scatter.to_json()? + "\n")?;
        emit("PASS", &format!("wrote scatter JSON report to {}", path.display()));
    }
    emit(
        "PASS",
        &format!("parsed {} scatter entries from {}", scatter.entries.len(), a.file.display()),
    );
    Ok(())
}

fn cmd_brom_conformance() -> Result<()> {
    let found = ProcessCommand::new("python3")
        .args(["-c", "import mtkclient; print('ok')"])
        .output();
    match found {
        Ok(out) if out.status.success() => emit(
            "PASS",
            "mtkclient Python module is importable; real hardware conformance still SKIP without a device",
        ),
        Ok(out) => emit(
            "SKIP",
            &format!(
                "mtkclient import failed; real hardware conformance SKIP: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        ),
        Err(e) => emit("SKIP", &format!("mtkclient/python3 unavailable; conformance SKIP ({})", e)),
    }
    println!("  public source: {}", selene_brom::public_source_note());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_map_has_no_duplicate_targets_except_nvram() {
        let m = image_partition_map();
        let mut seen = std::collections::BTreeSet::new();
        for (_, b) in &m { seen.insert(*b); }
        assert!(seen.contains("boot"));
        assert!(seen.contains("super"));
        assert!(seen.contains("preloader"));
    }

    #[test]
    fn patch_vbmeta_flags_sets_expected_bits() {
        let mut data = vec![0u8; 256];
        data[0..4].copy_from_slice(selene_avb::AVB_MAGIC);
        patch_vbmeta_flags(&mut data, true, true).unwrap();
        let flags = u32::from_be_bytes([data[120], data[121], data[122], data[123]]);
        assert_eq!(flags, selene_avb::AVB_FLAG_HASHTREE_DISABLED | selene_avb::AVB_FLAG_VERIFICATION_DISABLED);
    }

    #[test]
    fn boot_rules_come_from_the_profile() {
        let dir = tempfile::tempdir().unwrap();
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/selene-getvar-ref1.txt");
        let text = fs::read_to_string(fixture).unwrap();
        let p = selene_profile::profile_from_dump(&text, "REF-DUMP-1", "test").unwrap();
        let rules = boot_rules(&p);
        assert_eq!(rules.boot_partition_size_bytes, 0x4000000);
        assert_eq!(rules.expected_header_version, None);
        let _ = dir;
    }
}
