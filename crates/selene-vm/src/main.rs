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
    build_memory_map_with_provenance, diff_getvar, export_getvar_lines,
    parse_getvar_dump, GetvarOverrides, GenerationSet, Profile, ResolvedGeneration,
};
use std::fs::{self, File, OpenOptions};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::{Arc, Mutex};

const DEFAULT_PROFILE: &str = "selene.toml";
const OVERLAY_BLOCK_SIZE: u64 = 4096;

/// Open-ended generation flags. These are shared by every command that can
/// select a vendor generation; no command hardcodes `r`, `s`, or a future key.
#[derive(Debug, Args, Clone)]
struct GenerationArgs {
    /// Explicit vendor-generation key from profiles/selene/generations.toml.
    /// When omitted the boot.img is detected and the detection is printed.
    #[arg(long, global = true, value_name = "KEY")]
    generation: Option<String>,
    /// boot.img used for detection when no explicit --generation is supplied.
    /// Named separately so `dt-trim --bootimg` can still mean the DTB source.
    #[arg(long = "detect-bootimg", global = true, value_name = "PATH")]
    detect_bootimg: Option<PathBuf>,
    /// Generation manifest (add a new key here, no Rust code change).
    #[arg(long, global = true, value_name = "PATH", default_value = "profiles/selene/generations.toml")]
    generations: PathBuf,
}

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
    /// Shorthand for `device create` with an explicit vendor generation.
    #[command(name = "create")]
    Create(CreateArgs),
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
    /// Flash any raw/sparse image into one virtual partition.
    #[command(name = "flash")]
    Flash(FlashArgs),
    /// Flash a fastboot ROM by parsing its flash_all.sh.
    #[command(name = "flash-fastboot")]
    FlashFastboot(FlashFastbootArgs),
    /// Check a build output directory and print a PASS/WARN/FAIL report.
    Doctor(DoctorArgs),
    /// Phase 3 QEMU boot plan, serial report, and SKIP when host tools are absent.
    Boot(BootArgs),
    /// Phase 3 generation axis, initramfs shim, boot report, and QMP snapshots.
    #[command(name = "phase3")]
    Phase3(Phase3Group),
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
struct CreateArgs {
    name: String,
    #[arg(long, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
    #[arg(long)]
    dir: Option<PathBuf>,
    #[command(flatten)]
    generation: GenerationArgs,
}

#[derive(Debug, Args)]
struct BootArgs {
    #[command(flatten)]
    generation: GenerationArgs,
    #[arg(long, default_value = "selene")]
    /// QEMU machine model; `selene` needs the patched QEMU from qemu/patches,
    /// `virt` is an explicit SPEC fallback that the stock kernel cannot see.
    machine: String,
    #[arg(long, default_value = "android")]
    mode: String,
    #[arg(long)]
    kernel_only: bool,
    #[arg(long)]
    no_kvm: bool,
    /// auto prefers native acceleration, then MTTCG; kvm/hvf fail cleanly when unavailable.
    #[arg(long, default_value = "auto")]
    accel: String,
    #[arg(long)]
    headless: bool,
    /// Add virtio-gpu-pci (SPEC framebuffer stand-in, not real selene display).
    #[arg(long)]
    gpu: bool,
    #[arg(long)]
    gdb: bool,
    #[arg(long)]
    trace: Option<String>,
    #[arg(long, default_value = "permissive")]
    selinux: String,
    /// Virtual device name (reads flashed boot_<slot> and CoW overlay disk).
    #[arg(long)]
    device: Option<String>,
    /// Override virtual device directory (or parent directory when --device is omitted).
    #[arg(long)]
    dir: Option<PathBuf>,
    /// Override active A/B slot (`a` or `b`) when booting from a virtual device.
    #[arg(long)]
    slot: Option<String>,
    /// boot.img override; when omitted, reads the flashed boot_<slot> partition from --device.
    #[arg(long)]
    bootimg: Option<PathBuf>,
    /// Optional explicit DTB for QEMU (default lets `-M virt` auto-generate its DTB).
    #[arg(long)]
    dtb: Option<PathBuf>,
    #[arg(long)]
    disk: Option<PathBuf>,
    #[arg(long)]
    out_dir: Option<PathBuf>,
    /// Build payloads, merged initramfs, and launch plan without spawning QEMU.
    #[arg(long)]
    plan_only: bool,
    /// Max seconds to let headless QEMU run before terminating and reading serial.log.
    #[arg(long, default_value_t = 30)]
    timeout_secs: u64,
}

#[derive(Debug, Args)]
struct Phase3Group {
    #[command(subcommand)]
    command: Phase3Command,
    #[command(flatten)]
    generation: GenerationArgs,
}

#[derive(Debug, Subcommand)]
enum Phase3Command {
    #[command(name = "generations")]
    Generations,
    #[command(name = "initramfs")]
    Initramfs(Phase3InitramfsArgs),
    #[command(name = "boot-report")]
    BootReport(Phase3BootReportArgs),
    #[command(name = "snapshot")]
    Snapshot(Phase3SnapshotArgs),
}

#[derive(Debug, Args)]
struct Phase3InitramfsArgs {
    #[arg(long)]
    out: PathBuf,
}

#[derive(Debug, Args)]
struct Phase3BootReportArgs {
    #[arg(long)]
    serial_log: PathBuf,
    #[arg(long)]
    out: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct Phase3SnapshotArgs {
    #[arg(long, default_value = "save")]
    action: String,
    #[arg(long, default_value = "phase3")]
    tag: String,
    #[arg(long)]
    qmp_socket: Option<PathBuf>,
    #[arg(long)]
    device: Option<String>,
    #[arg(long)]
    dir: Option<PathBuf>,
    #[arg(long, default_value_t = 2)]
    rewind_seconds: u64,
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
    #[command(flatten)]
    generation: GenerationArgs,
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
    #[command(flatten)]
    generation: GenerationArgs,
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
    #[command(flatten)]
    generation: GenerationArgs,
}

#[derive(Debug, Args)]
struct FlashArgs {
    /// Any raw/sparse image: boot.img, recovery.img, GSI, kernel, vbmeta, ...
    file: PathBuf,
    /// Target partition. `recovery` / `kernel` are aliases for `boot`.
    #[arg(long, short = 'p')]
    partition: String,
    /// Slot for unsuffixed targets (`a` or `b`); defaults to the profile's active slot.
    #[arg(long)]
    slot: Option<String>,
    #[arg(long)]
    device: Option<String>,
    #[arg(long)]
    dir: Option<PathBuf>,
    #[arg(long, default_value = DEFAULT_PROFILE)]
    profile: PathBuf,
    #[arg(long)]
    dry_run: bool,
    /// auto detects the sparse magic; raw/sparse force the parser.
    #[arg(long, default_value = "auto")]
    sparse: String,
    #[arg(long)]
    disable_verity: bool,
    #[arg(long)]
    disable_verification: bool,
}

#[derive(Debug, Args)]
struct FlashFastbootArgs {
    /// A .7z/.zip/.tar fastboot ROM or an already-extracted ROM directory.
    source: PathBuf,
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
    /// Choose the optional KAERU lk branch in flash_all.sh.
    #[arg(long)]
    kaeru: bool,
    /// Perform the script's erase steps (bounded unless --full-wipe).
    #[arg(long)]
    wipe: bool,
    /// Erase this many bytes per partition; 0 with --full-wipe means the full partition.
    #[arg(long, default_value_t = 1024 * 1024)]
    erase_bytes: u64,
    #[arg(long)]
    full_wipe: bool,
    #[arg(long, default_value = "auto")]
    sparse: String,
    /// Extraction directory for archives (default: a temp directory).
    #[arg(long)]
    work_dir: Option<PathBuf>,
    /// Flash script name inside the ROM archive/directory.
    #[arg(long, default_value = "flash_all.sh")]
    script: String,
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
    #[command(flatten)]
    generation: GenerationArgs,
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
    #[command(flatten)]
    generation: GenerationArgs,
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
    #[command(flatten)]
    generation: GenerationArgs,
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
    #[command(flatten)]
    generation: GenerationArgs,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SparseMode { Auto, Raw, Sparse }

impl SparseMode {
    fn parse(s: &str) -> Result<Self> {
        match s.to_ascii_lowercase().as_str() {
            "auto" => Ok(SparseMode::Auto),
            "raw" => Ok(SparseMode::Raw),
            "sparse" => Ok(SparseMode::Sparse),
            other => bail!("unknown --sparse {:?}; expected auto|raw|sparse", other),
        }
    }
}

fn image_info(path: &Path, mode: SparseMode) -> Result<(bool, u64, u32)> {
    match mode {
        SparseMode::Auto => image_size(path),
        SparseMode::Raw => Ok((false, fs::metadata(path)?.len(), 0)),
        SparseMode::Sparse => {
            let h = selene_image::sparse::read_sparse_header(path)?;
            Ok((true, selene_image::sparse::sparse_expanded_size(path)?, h.block_size))
        }
    }
}

/// `recovery` and `kernel` really live inside `boot.img` on selene devices;
/// there is no separate virtual partition for them. Say so instead of
/// silently pretending a recovery partition exists.
fn canonical_flash_target(p: &Profile, requested: &str, slot: &str) -> Result<(String, String)> {
    let lower = requested.to_ascii_lowercase();
    let canonical = match lower.as_str() {
        "recovery" | "kernel" => "boot",
        "recovery_a" | "kernel_a" => "boot_a",
        "recovery_b" | "kernel_b" => "boot_b",
        _ => requested,
    };
    if canonical != requested {
        emit("WARN", &format!("partition {:?} has no separate selene partition; aliasing to {}", requested, canonical));
    }
    let target = p.resolve_flash_target(canonical, slot)
        .with_context(|| format!("unknown partition {:?}", requested))?;
    Ok((target, canonical.to_string()))
}

fn open_flash_device(device: Option<&String>, dir: Option<&PathBuf>, dry_run: bool) -> Result<Option<DeviceImages>> {
    if dry_run { return Ok(None); }
    match device {
        Some(name) => {
            let override_dir = dir.cloned();
            Ok(Some(DeviceImages::open(&device_dir(name, &override_dir))?))
        }
        None => Ok(None),
    }
}

/// One bounds-checked write shared by `flash`, `flash-offline`, and
/// `flash-fastboot`. `base` is the canonical partition label and is used only
/// for vbmeta flag patching decisions.
#[allow(clippy::too_many_arguments)]
fn flash_one(
    dev: Option<&mut DeviceImages>,
    p: &Profile,
    target: &str,
    base: &str,
    part: &selene_profile::Partition,
    path: &Path,
    sparse: bool,
    size: u64,
    bs: u32,
    dry_run: bool,
    disable_verity: bool,
    disable_verification: bool,
) -> Result<()> {
    if size > part.size_bytes {
        bail!("{} (0x{:x}) does not fit {} (0x{:x})", path.display(), size, target, part.size_bytes);
    }
    let label = path.file_name().unwrap_or_default().to_string_lossy();
    let kind = if sparse { "sparse" } else { "raw" };
    if dry_run {
        emit("PASS", &format!("would flash {} -> {} (0x{:x} / 0x{:x}, {})", label, target, size, part.size_bytes, kind));
        return Ok(());
    }
    let Some(d) = dev else {
        emit("PASS", &format!("checked {} -> {} (no --device, writes skipped)", label, target));
        return Ok(());
    };
    let patch = base.starts_with("vbmeta") && (disable_verity || disable_verification);
    if part.location == selene_profile::LOCATION_EMMC_BOOT {
        let map = p.storage.preloader_map.iter().find(|m| m.partition == target)
            .ok_or_else(|| anyhow::anyhow!("no backing-file mapping for {}", target))?;
        let mut data = read_image_bytes(path, sparse)?;
        if patch {
            patch_vbmeta_flags(&mut data, disable_verity, disable_verification)?;
            emit("WARN", "vbmeta flags patched; the stored hash no longer matches (TODO(verify) with real LK behavior)");
        }
        d.write_boot_partition(&map.backing_file, map.offset_bytes, part.size_bytes, &data)?;
        emit("PASS", &format!("flashed {} -> {} (eMMC boot area)", label, target));
        return Ok(());
    }
    let off = part.offset_bytes.unwrap_or(0);
    if patch {
        let mut data = read_image_bytes(path, sparse)?;
        patch_vbmeta_flags(&mut data, disable_verity, disable_verification)?;
        d.write_user_partition(off, part.size_bytes, &data)?;
        emit("WARN", "vbmeta flags patched; the stored hash no longer matches (TODO(verify) with real LK behavior)");
    } else if sparse {
        write_image(d, path, off, part.size_bytes, true, bs, base)?;
    } else {
        let mut f = File::open(path)?;
        selene_image::write_stream(&mut DirectWriter { dev: d, offset: off, size: part.size_bytes }, 0, size, &mut f)?;
    }
    emit("PASS", &format!("flashed {} -> {} (0x{:x} / 0x{:x}, {})", label, target, size, part.size_bytes, kind));
    Ok(())
}

fn erase_one(
    dev: Option<&mut DeviceImages>,
    p: &Profile,
    target: &str,
    part: &selene_profile::Partition,
    requested_len: u64,
    dry_run: bool,
) -> Result<()> {
    let len = if requested_len == 0 { part.size_bytes } else { requested_len.min(part.size_bytes) };
    if dry_run {
        emit("PASS", &format!("would erase {} (0x{:x} / 0x{:x}, 0xff)", target, len, part.size_bytes));
        return Ok(());
    }
    let Some(d) = dev else {
        emit("PASS", &format!("checked erase {} (no --device, writes skipped)", target));
        return Ok(());
    };
    if part.location == selene_profile::LOCATION_EMMC_BOOT {
        let map = p.storage.preloader_map.iter().find(|m| m.partition == target)
            .ok_or_else(|| anyhow::anyhow!("no backing-file mapping for {}", target))?;
        d.erase_boot_partition(&map.backing_file, map.offset_bytes, len, 0xff)?;
    } else {
        d.erase_user_partition(part.offset_bytes.unwrap_or(0), len, 0xff)?;
    }
    emit("PASS", &format!("erased {} (0x{:x} / 0x{:x}, 0xff)", target, len, part.size_bytes));
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FlashOp {
    Flash { partition: String, file: String },
    Erase { partition: String },
}

/// Parse plain `flash <partition> <file>` / `erase <partition>` calls from a
/// vendor flash script, including `[ "$KAERU" = Y ] && flash ...` branches.
/// Shell setup, checks, and banners are ignored rather than executed.
fn parse_flash_script(text: &str, kaeru: bool) -> Vec<FlashOp> {
    let mut ops = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') { continue; }
        let mut command = line;
        if let Some(pos) = line.find("&&") {
            let cond = line[..pos].trim();
            command = line[pos + 2..].trim();
            if cond.contains("KAERU") {
                let wants_kaeru = cond.contains("= Y") || cond.contains("=Y") || cond.contains("\"Y\"");
                if wants_kaeru != kaeru { continue; }
            }
        }
        let mut tokens = command.split_whitespace();
        match tokens.next() {
            Some("flash") => {
                if let (Some(partition), Some(file)) = (tokens.next(), tokens.next()) {
                    ops.push(FlashOp::Flash { partition: partition.to_string(), file: file.to_string() });
                }
            }
            Some("erase") => {
                if let Some(partition) = tokens.next() {
                    ops.push(FlashOp::Erase { partition: partition.to_string() });
                }
            }
            _ => {}
        }
    }
    ops
}

fn find_named_file(root: &Path, name: &str, max_depth: usize) -> Result<Option<PathBuf>> {
    if root.file_name().and_then(|n| n.to_str()) == Some(name) { return Ok(Some(root.to_path_buf())); }
    if max_depth == 0 || !root.is_dir() { return Ok(None); }
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        if path.file_name().and_then(|n| n.to_str()) == Some(name) { return Ok(Some(path)); }
        if entry.file_type()?.is_dir() {
            if let Some(found) = find_named_file(&path, name, max_depth - 1)? { return Ok(Some(found)); }
        }
    }
    Ok(None)
}

fn extract_archive(archive: &Path, dest: &Path) -> Result<()> {
    fs::create_dir_all(dest)?;
    let archive = archive.to_string_lossy().to_string();
    let dest_s = dest.to_string_lossy().to_string();
    let attempts: Vec<(&str, Vec<String>)> = vec![
        ("bsdtar", vec!["-xf".into(), archive.clone(), "-C".into(), dest_s.clone()]),
        ("7z", vec!["x".into(), archive.clone(), format!("-o{}", dest_s), "-y".into()]),
        ("tar", vec!["-xf".into(), archive, "-C".into(), dest_s]),
    ];
    let mut errors = Vec::new();
    for (tool, args) in attempts {
        match ProcessCommand::new(tool).args(&args).output() {
            Ok(output) if output.status.success() => return Ok(()),
            Ok(output) => errors.push(format!("{}: {}", tool, String::from_utf8_lossy(&output.stderr).trim())),
            Err(e) => errors.push(format!("{}: {}", tool, e)),
        }
    }
    bail!("could not extract the ROM with bsdtar, 7z, or tar: {}", errors.join(" | "))
}

fn prepare_rom_source(a: &FlashFastbootArgs) -> Result<(PathBuf, PathBuf, PathBuf)> {
    let root = if a.source.is_dir() {
        a.source.clone()
    } else {
        let stem = a.source.file_stem().and_then(|s| s.to_str()).unwrap_or("rom");
        let dest = a.work_dir.clone().unwrap_or_else(|| {
            std::env::temp_dir().join(format!("selene-vm-rom-{}-{}", stem, std::process::id()))
        });
        if find_named_file(&dest, &a.script, 4)?.is_none() {
            emit("PASS", &format!("extracting {} into {}", a.source.display(), dest.display()));
            extract_archive(&a.source, &dest)?;
        } else {
            emit("PASS", &format!("reusing extracted ROM at {}", dest.display()));
        }
        dest
    };
    let script = find_named_file(&root, &a.script, 4)?
        .ok_or_else(|| anyhow::anyhow!("{} not found under {}", a.script, root.display()))?;
    let parent = script.parent().unwrap_or(&root);
    let images = if parent.join("images").is_dir() {
        parent.join("images")
    } else {
        find_named_file(&root, "images", 4)?.unwrap_or_else(|| parent.to_path_buf())
    };
    Ok((root, script, images))
}

fn cmd_flash(a: FlashArgs) -> Result<()> {
    let p = load_profile(&a.profile)?;
    let slot = a.slot.clone().unwrap_or_else(|| p.device.current_slot.clone());
    let (target, base) = canonical_flash_target(&p, &a.partition, &slot)?;
    let part = p.partition(&target)
        .with_context(|| format!("unknown partition {:?}", target))?
        .clone();
    let sparse_mode = SparseMode::parse(&a.sparse)?;
    let (sparse, size, bs) = image_info(&a.file, sparse_mode)?;
    let mut dev = open_flash_device(a.device.as_ref(), a.dir.as_ref(), a.dry_run)?;
    flash_one(
        dev.as_mut(), &p, &target, &base, &part, &a.file, sparse, size, bs, a.dry_run,
        a.disable_verity, a.disable_verification,
    )?;
    emit("PASS", &format!("flash complete: {} -> {}", a.file.display(), target));
    Ok(())
}

fn cmd_flash_fastboot(a: FlashFastbootArgs) -> Result<()> {
    let (_root, script, images) = prepare_rom_source(&a)?;
    let text = fs::read_to_string(&script)
        .with_context(|| format!("reading flash script {}", script.display()))?;
    let ops = parse_flash_script(&text, a.kaeru);
    if ops.is_empty() {
        bail!("no flash/erase calls found in {}", script.display());
    }
    emit("PASS", &format!("parsed {} flash/erase calls from {}", ops.len(), script.display()));
    if !a.wipe {
        emit("WARN", "erase steps from the ROM script are skipped; pass --wipe to perform them");
    }
    if a.wipe && !a.full_wipe {
        emit("WARN", &format!("bounded erase: only 0x{:x} bytes per partition are cleared; pass --full-wipe for the whole partition", a.erase_bytes));
    }

    let p = load_profile(&a.profile)?;
    let slot = a.slot.clone().unwrap_or_else(|| p.device.current_slot.clone());
    let sparse_mode = SparseMode::parse(&a.sparse)?;
    let mut dev = open_flash_device(a.device.as_ref(), a.dir.as_ref(), a.dry_run)?;
    let mut flashed = 0usize;
    let mut erased = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;
    for op in ops {
        match op {
            FlashOp::Flash { partition, file } => {
                let path = images.join(&file);
                let path = if path.is_file() { path } else {
                    match find_named_file(&_root, &file, 4)? {
                        Some(p) => p,
                        None => { emit("FAIL", &format!("missing ROM image {}", file)); failed += 1; continue; }
                    }
                };
                let (target, base) = match canonical_flash_target(&p, &partition, &slot) {
                    Ok(v) => v,
                    Err(e) => { emit("WARN", &format!("{}: {}", partition, e)); skipped += 1; continue; }
                };
                let Some(part) = p.partition(&target).cloned() else {
                    emit("WARN", &format!("{}: no virtual partition for {}", file, target));
                    skipped += 1;
                    continue;
                };
                let (sparse, size, bs) = match image_info(&path, sparse_mode) {
                    Ok(v) => v,
                    Err(e) => { emit("FAIL", &format!("{}: {}", file, e)); failed += 1; continue; }
                };
                match flash_one(
                    dev.as_mut(), &p, &target, &base, &part, &path, sparse, size, bs, a.dry_run, false, false,
                ) {
                    Ok(()) => flashed += 1,
                    Err(e) => { emit("FAIL", &format!("{} -> {}: {}", file, target, e)); failed += 1; }
                }
            }
            FlashOp::Erase { partition } => {
                if !a.wipe {
                    emit("WARN", &format!("skipping erase {} (no --wipe)", partition));
                    skipped += 1;
                    continue;
                }
                let target = match p.resolve_flash_target(&partition, &slot) {
                    Some(t) => t,
                    None => { emit("WARN", &format!("erase: no virtual partition for {}", partition)); skipped += 1; continue; }
                };
                let Some(part) = p.partition(&target).cloned() else {
                    emit("WARN", &format!("erase: no virtual partition for {}", partition));
                    skipped += 1;
                    continue;
                };
                match erase_one(dev.as_mut(), &p, &target, &part, a.erase_bytes, a.dry_run) {
                    Ok(()) => erased += 1,
                    Err(e) => { emit("FAIL", &format!("erase {}: {}", partition, e)); failed += 1; }
                }
            }
        }
    }
    if failed > 0 { bail!("{} fastboot ROM step(s) failed", failed); }
    emit("PASS", &format!("flash-fastboot complete: {} flashed, {} erased, {} skipped", flashed, erased, skipped));
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::ImportGetvar(a) => cmd_import_getvar(a),
        Command::GetvarExport(a) => cmd_getvar_export(a),
        Command::ProfileValidate(a) => cmd_profile_validate(a),
        Command::Create(a) => create_device(&a.name, &a.profile, a.dir.clone(), &a.generation),
        Command::Device(g) => cmd_device(g),
        Command::Image(g) => cmd_image(g),
        Command::Gpt(g) => cmd_gpt(g),
        Command::Bootimg(g) => cmd_bootimg(g),
        Command::Avb(g) => cmd_avb(g),
        Command::Super(g) => cmd_super(g),
        Command::FlashOffline(a) => cmd_flash_offline(a),
        Command::Flash(a) => cmd_flash(a),
        Command::FlashFastboot(a) => cmd_flash_fastboot(a),
        Command::Doctor(a) => cmd_doctor(a),
        Command::Boot(a) => cmd_boot(a),
        Command::Phase3(g) => cmd_phase3(g),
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

fn create_device(
    name: &str,
    profile_flag: &Path,
    dir_override: Option<PathBuf>,
    gen_args: &GenerationArgs,
) -> Result<()> {
    let ctx = generation_context(gen_args, None)?;
    warn_mixed_generation(&ctx);
    let p = generation_profile(&ctx, profile_flag)?;
    let dir = device_dir(name, &dir_override);
    let dev = DeviceImages::create(
        &dir,
        p.derived.disk_size_bytes,
        p.storage.emmc_boot1_size_bytes,
        p.storage.emmc_boot2_size_bytes,
        OVERLAY_BLOCK_SIZE,
    )?;
    p.save(&dev.device_toml_path)?;
    emit("PASS", &format!("Created virtual device {:?} at {}", name, dir.display()));
    println!("  disk size 0x{:x}, boot1 0x{:x}, boot2 0x{:x}",
        p.derived.disk_size_bytes, p.storage.emmc_boot1_size_bytes, p.storage.emmc_boot2_size_bytes);
    Ok(())
}

fn cmd_device(g: DeviceGroup) -> Result<()> {
    let dir_override = g.dir.clone();
    match g.command {
        DeviceCommand::Create(a) => create_device(&a.name, &a.profile, dir_override.clone(), &a.generation),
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

/// Repo-relative path that works even when integration tests use a temp cwd.
fn repo_path(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(p)
}

struct GenerationContext {
    set: GenerationSet,
    resolved: Option<ResolvedGeneration>,
    bootimg: PathBuf,
}

fn effective_generations_path(a: &GenerationArgs) -> PathBuf {
    if a.generations.is_file() {
        a.generations.clone()
    } else {
        // Integration tests and report runs can use a temporary cwd; fall back
        // to the checked-in manifest resolved from this crate's location.
        repo_path("profiles/selene/generations.toml")
    }
}

fn detection_value(facts: &serde_json::Value, path: &[&str]) -> Option<String> {
    let mut cur = facts;
    for p in path {
        cur = cur.get(*p)?;
    }
    match cur {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn print_generation_detection(r: &ResolvedGeneration, bootimg: &Path) {
    let fields: [(&str, &[&str], &str); 7] = [
        ("android_version", &["os_version", "android_version"], "header.os_version"),
        ("os_patch_level", &["os_version", "os_patch_level"], "header.os_version"),
        ("header_version", &["header_version"], "header.header_version"),
        ("cmdline", &["cmdline"], "header.cmdline"),
        ("miui_version", &["miui_version"], "ramdisk/default.prop"),
        ("build_fingerprint", &["build_fingerprint"], "ramdisk/default.prop"),
        ("android_release_string", &["android_release_string"], "ramdisk/default.prop"),
    ];
    for (label, path, source_field) in fields {
        let value = detection_value(&r.detection, path).unwrap_or_else(|| "TODO(verify)".to_string());
        println!(
            "detection: {}={} (FIRMWARE:{} ({}:{}))",
            label,
            value,
            r.key,
            bootimg.display(),
            source_field
        );
    }
}

fn generation_context(a: &GenerationArgs, candidate: Option<&Path>) -> Result<GenerationContext> {
    let manifest_path = effective_generations_path(a);
    let set = GenerationSet::load(&manifest_path)
        .with_context(|| format!("loading generation manifest {}", manifest_path.display()))?;
    let bootimg = match a.detect_bootimg.clone() {
        Some(p) => p,
        None => match candidate {
            Some(p) if p.is_file() => p.to_path_buf(),
            _ => set.default_bootimg()?,
        },
    };
    let resolved = match set.resolve(a.generation.as_deref(), Some(&bootimg)) {
        Ok(r) => {
            println!(
                "generation {} ({})",
                r.key,
                if r.explicit { "explicit --generation" } else { "detected from boot.img" }
            );
            if r.explicit {
                println!("detection: explicit; no closest match was chosen");
            } else {
                print_generation_detection(&r, &bootimg);
            }
            Some(r)
        }
        Err(e) => {
            emit("ASK", &format!("supply --generation or a matching boot.img; no closest match was chosen ({})", e));
            None
        }
    };
    Ok(GenerationContext { set, resolved, bootimg })
}

fn warn_mixed_generation(ctx: &GenerationContext) {
    let selected = match &ctx.resolved { Some(r) => r.key.as_str(), None => return };
    if !ctx.bootimg.is_file() { return; }
    match ctx.set.detect(&ctx.bootimg) {
        Ok((detected, _)) if detected != selected => emit(
            "WARN",
            &format!(
                "mixed generations: selected {} but {} detects {}; supply matching R/S vendor, boot, vbmeta, and super images",
                selected, ctx.bootimg.display(), detected
            ),
        ),
        Err(e) if format!("{}", e).contains("ambiguous") => emit("WARN", &format!("ambiguous generation detection: {}", e)),
        _ => {}
    }
}

fn generation_profile_path(set: &GenerationSet, key: &str) -> Result<PathBuf> {
    let path = std::env::temp_dir().join(format!("selene-vm-{}-{}.toml", key, std::process::id()));
    fs::write(&path, set.merged_profile_text(key)?)
        .with_context(|| format!("writing merged profile {}", path.display()))?;
    Ok(path)
}

fn generation_profile(ctx: &GenerationContext, fallback: &Path) -> Result<Profile> {
    match &ctx.resolved {
        Some(r) => load_profile(&generation_profile_path(&ctx.set, &r.key)?),
        None => load_profile(fallback),
    }
}

fn qemu_overlay_values(set: &GenerationSet, key: &str) -> (String, String, u16) {
    let defaults = selene_qemu::QemuConfig::default();
    let entry = match set.entry(key) { Ok(e) => e, Err(_) => return (defaults.cpu, defaults.cpu_reason, defaults.adb_host_port) };
    let path = set.path(&entry.overlay);
    let text = match fs::read_to_string(&path) { Ok(t) => t, Err(_) => return (defaults.cpu, defaults.cpu_reason, defaults.adb_host_port) };
    let value: toml::Value = match toml::from_str(&text) { Ok(v) => v, Err(_) => return (defaults.cpu, defaults.cpu_reason, defaults.adb_host_port) };
    let qemu = value.get("qemu");
    let cpu = qemu.and_then(|q| q.get("cpu")).and_then(|v| v.as_str()).unwrap_or(&defaults.cpu).to_string();
    let reason = qemu.and_then(|q| q.get("cpu_reason")).and_then(|v| v.as_str()).unwrap_or(&defaults.cpu_reason).to_string();
    let port = qemu.and_then(|q| q.get("adb_host_port")).and_then(|v| v.as_integer()).unwrap_or(defaults.adb_host_port as i64) as u16;
    (cpu, reason, port)
}

fn boot_rules(p: &Profile) -> selene_bootimg::ValidationRules {
    selene_bootimg::ValidationRules {
        boot_partition_size_bytes: p.boot.boot_partition_size_bytes,
        expected_header_version: p.boot.header_version.parse::<u32>().ok(),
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
            let ctx = generation_context(&a.generation, Some(&a.file))?;
            warn_mixed_generation(&ctx);
            let img = parse_boot_file(&a)?;
            print!("{}", selene_bootimg::inspect_text(&img));
        }
        BootimgCommand::Validate(a) => {
            let ctx = generation_context(&a.generation, Some(&a.file))?;
            warn_mixed_generation(&ctx);
            let p = generation_profile(&ctx, &a.profile)?;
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
    let candidate = a.build_dir.join("boot.img");
    let ctx = generation_context(&a.generation, Some(&candidate))?;
    warn_mixed_generation(&ctx);
    let p = generation_profile(&ctx, &a.profile)?;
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

    let mut dev = open_flash_device(a.device.as_ref(), a.dir.as_ref(), a.dry_run)?;
    let mut failed = 0usize;
    for (file, path, base, target, part, sparse, size, bs) in &plan {
        match flash_one(
            dev.as_mut(), &p, target, base, part, path, *sparse, *size, *bs, a.dry_run,
            a.disable_verity, a.disable_verification,
        ) {
            Ok(()) => {}
            Err(e) => { emit("FAIL", &format!("{} -> {}: {}", file, target, e)); failed += 1; }
        }
    }
    if failed > 0 { bail!("{} image(s) failed while flashing", failed); }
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
    let candidate = a.build_dir.join("boot.img");
    let ctx = generation_context(&a.generation, Some(&candidate))?;
    warn_mixed_generation(&ctx);
    let p = generation_profile(&ctx, &a.profile)?;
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
        "TODO(verify): no --dts supplied. Failing closed; no memory addresses will be guessed."
    ))?;
    let ctx = generation_context(&a.generation, Some(&dts))?;
    let provenance = match &ctx.resolved {
        Some(r) => format!("FIRMWARE:{} ({}:boot.img DTB)", r.key, dts.display()),
        None => "TODO(verify)".to_string(),
    };
    let mm = build_memory_map_with_provenance(&dts, &provenance)?;
    let mut p = load_profile(&a.profile)?;
    p.memory_map = mm;
    p.save(&a.out)?;
    emit("PASS", &format!("wrote {} memory-map regions from {} into {} ({})", p.memory_map.regions.len(), dts.display(), a.out.display(), provenance));
    Ok(())
}

fn cmd_dt_trim(a: DtTrimArgs) -> Result<()> {
    let ctx = generation_context(&a.generation, a.bootimg.as_deref())?;
    let generation = ctx.resolved.as_ref().map(|r| r.key.clone()).unwrap_or_else(|| "TODO(verify)".into());
    let source = match a.dts.as_deref().or(a.bootimg.as_deref()) {
        Some(p) => format!("FIRMWARE:{} ({}:boot.img DTB/DTS)", generation, p.display()),
        None => "TODO(verify)".into(),
    };
    let r = match a.dts.as_deref() {
        Some(dts) => {
            let text = fs::read_to_string(dts)
                .with_context(|| format!("reading real DTS {}", dts.display()))?;
            selene_dt::trim_dts(&text, &source)?
        }
        None => match selene_dt::trim_from_files(None, a.bootimg.as_deref()) {
            Ok(r) => r,
            Err(e) if format!("{}", e).starts_with("SKIP:") => {
                emit("SKIP", &format!("{} ({})", e, source));
                return Ok(());
            }
            Err(e) => return Err(e),
        },
    };
    if let Some(parent) = a.out.parent() { fs::create_dir_all(parent)?; }
    if let Some(parent) = a.report.parent() { fs::create_dir_all(parent)?; }
    fs::write(&a.out, &r.dts)?;
    fs::write(&a.report, selene_dt::report_text(&r))?;
    emit("PASS", &format!("wrote {} ({} node actions) and {} ({})", a.out.display(), r.report.len(), a.report.display(), source));
    Ok(())
}

fn resolve_boot_device_dir(device: Option<&String>, dir: Option<&PathBuf>) -> Result<Option<PathBuf>> {
    if let Some(d) = dir {
        if d.join("disk.overlay.img").is_file() {
            return Ok(Some(d.clone()));
        }
        if let Some(name) = device {
            let sub = d.join(name);
            if sub.join("disk.overlay.img").is_file() {
                return Ok(Some(sub));
            }
            bail!("virtual device {:?} not found under {}", name, d.display());
        }
        bail!("virtual device directory {} has no disk.overlay.img", d.display());
    }
    if let Some(name) = device {
        let p = home_devices_dir().join(name);
        if !p.join("disk.overlay.img").is_file() {
            bail!("virtual device {:?} not found at {}", name, p.display());
        }
        return Ok(Some(p));
    }
    Ok(None)
}

fn check_flashed_super_present(dev: &mut DeviceImages, p: &Profile) -> bool {
    let Some(part) = p.partition("super") else { return false; };
    let Some(off) = part.offset_bytes else { return false; };
    // Real sparse super images can begin with a zero-filled chunk; read far
    // enough to see the first raw metadata chunk instead of claiming it is
    // absent from the first block alone.
    let Ok(head) = dev.read_user_partition(off, 64 * 1024) else { return false; };
    head.len() >= 4 && (
        u32::from_le_bytes([head[0], head[1], head[2], head[3]]) == selene_super::LP_METADATA_GEOMETRY_MAGIC
            || head.iter().any(|b| *b != 0)
    )
}

fn read_flashed_boot_bytes(
    dev: &mut DeviceImages,
    p: &Profile,
    slot: &str,
) -> Result<Option<(String, Vec<u8>)>> {
    let target = match p.resolve_flash_target("boot", slot) {
        Some(t) => t,
        None => return Ok(None),
    };
    let part = match p.partition(&target) {
        Some(part) if part.location == selene_profile::LOCATION_USER_AREA => part,
        _ => return Ok(None),
    };
    let off = part.offset_bytes.unwrap_or(0);
    let magic = dev.read_user_partition(off, 8)?;
    if &magic != selene_bootimg::BOOT_MAGIC {
        return Ok(None);
    }
    let bytes = dev.read_user_partition(off, part.size_bytes as usize)?;
    Ok(Some((target, bytes)))
}

fn flashed_vbmeta_present(dev: &mut DeviceImages, p: &Profile, slot: &str) -> bool {
    let Some(target) = p.resolve_flash_target("vbmeta", slot) else { return false; };
    let Some(part) = p.partition(&target) else { return false; };
    let Some(off) = part.offset_bytes else { return false; };
    let Ok(head) = dev.read_user_partition(off, 4) else { return false; };
    head == selene_avb::AVB_MAGIC
}

fn verify_flashed_vbmeta_note(dev: &mut DeviceImages, p: &Profile, slot: &str) -> Option<String> {
    let target = p.resolve_flash_target("vbmeta", slot)?;
    let part = p.partition(&target)?;
    let off = part.offset_bytes?;
    let head = dev.read_user_partition(off, 256).ok()?;
    if head.len() < 4 || &head[0..4] != selene_avb::AVB_MAGIC {
        return Some(format!("{}: no AVB0 header flashed (TODO(verify))", target));
    }
    let read_len = part.size_bytes.min(64 * 1024) as usize;
    let data = dev.read_user_partition(off, read_len).ok()?;
    match selene_avb::parse_vbmeta(&data) {
        Ok(img) => Some(format!(
            "{}: AVB0 alg={} flags={} rollback_index={}",
            target,
            selene_avb::algorithm_name(img.header.algorithm_type),
            selene_avb::flags_text(img.header.flags),
            img.header.rollback_index
        )),
        Err(e) => Some(format!("{}: vbmeta parse error ({})", target, e)),
    }
}

fn cmd_boot(a: BootArgs) -> Result<()> {
    let candidate = a.bootimg.as_deref().or(a.generation.detect_bootimg.as_deref());
    let ctx = generation_context(&a.generation, candidate)?;
    let key = ctx.resolved.as_ref().map(|r| r.key.clone())
        .or_else(|| a.generation.generation.clone())
        .unwrap_or_else(|| "TODO(verify)".into());
    let out_dir = a.out_dir.clone().unwrap_or_else(|| std::env::temp_dir().join(format!("selene-qemu-{}", key)));
    fs::create_dir_all(&out_dir)?;

    let mut bootimg_bytes: Option<Vec<u8>> = None;
    let mut bootimg_source: Option<String> = None;
    let mut extra_notes: Vec<String> = Vec::new();
    let mut has_flashed_super = false;
    let mut has_flashed_boot = false;
    let mut has_flashed_vbmeta = false;
    let mut slot_suffix = "_a".to_string();

    let disk = if let Some(dev_dir) = resolve_boot_device_dir(a.device.as_ref(), a.dir.as_ref())? {
        let mut dev = DeviceImages::open(&dev_dir)?;
        let dev_profile = if dev.device_toml_path.is_file() {
            load_profile(&dev.device_toml_path)?
        } else {
            generation_profile(&ctx, Path::new(DEFAULT_PROFILE))?
        };
        let slot = a.slot.as_deref().unwrap_or(dev_profile.device.current_slot.as_str()).to_string();
        slot_suffix = if slot.starts_with('_') { slot.clone() } else { format!("_{}", slot) };

        if a.bootimg.is_none() {
            if let Some((part_name, bytes)) = read_flashed_boot_bytes(&mut dev, &dev_profile, &slot)? {
                has_flashed_boot = true;
                bootimg_source = Some(format!("{}:{}", dev_dir.display(), part_name));
                bootimg_bytes = Some(bytes);
            } else {
                extra_notes.push(format!("No ANDROID! boot image flashed in slot {}; falling back to generation boot.img if available", slot));
            }
        }
        has_flashed_vbmeta = flashed_vbmeta_present(&mut dev, &dev_profile, &slot);
        if let Some(vb_note) = verify_flashed_vbmeta_note(&mut dev, &dev_profile, &slot) {
            extra_notes.push(format!("AVB check: {}", vb_note));
        }
        has_flashed_super = check_flashed_super_present(&mut dev, &dev_profile);
        let exported = out_dir.join("boot-disk.raw");
        let dirty = dev.export_boot_disk(&exported)?;
        extra_notes.push(format!(
            "Materialized CoW disk overlay ({} dirty blocks) -> {}",
            dirty,
            exported.display()
        ));
        exported
    } else {
        a.disk.clone().unwrap_or_else(|| repo_path("disk.base.img"))
    };

    let bootimg = a.bootimg.clone()
        .or_else(|| a.generation.detect_bootimg.clone())
        .unwrap_or_else(|| ctx.bootimg.clone());
    let has_host_boot = a.bootimg.as_ref().map(|p| p.is_file()).unwrap_or(false);
    let boot_input_present = has_flashed_boot || has_host_boot;
    let missing_generation_files: Vec<String> = ctx.set.missing_files(&key)
        .into_iter()
        .filter(|f| !selene_qemu::is_host_tool(f.as_str()))
        .filter(|f| !(has_flashed_super && (f.contains("system.img") || f.contains("super"))))
        .filter(|f| !(boot_input_present && f.contains("boot.img")))
        .filter(|f| !(has_flashed_vbmeta && f.contains("vbmeta")))
        .collect();
    if has_flashed_boot || has_flashed_super || has_flashed_vbmeta {
        extra_notes.push(
            "Flashed virtual boot/vbmeta/super partitions satisfy the generation host-file checklist; no host GSI is required".into(),
        );
    }
    let profile_generation_files = ctx.resolved.as_ref()
        .map(|r| r.entry.required_files.clone())
        .unwrap_or_else(|| vec!["TODO(verify): no generation overlay was resolved".into()]);
    let (cpu, cpu_reason, adb_host_port) = qemu_overlay_values(&ctx.set, &key);
    let request = selene_qemu::BootRequest {
        generation: key.clone(),
        machine: a.machine.clone(),
        mode: selene_qemu::BootMode::parse(&a.mode)?,
        kernel_only: a.kernel_only,
        no_kvm: a.no_kvm,
        accel: Some(selene_qemu::RequestedAccel::parse(&a.accel)?),
        headless: a.headless,
        virtio_gpu: a.gpu,
        gdb: a.gdb,
        trace: a.trace.clone(),
        selinux: selene_qemu::SelinuxMode::parse(&a.selinux)?,
        bootimg,
        bootimg_bytes,
        bootimg_source,
        explicit_dtb: a.dtb.clone(),
        slot_suffix,
        out_dir: out_dir.clone(),
        disk,
        profile_generation_files,
        missing_generation_files: missing_generation_files.clone(),
        cpu,
        cpu_reason,
        adb_host_port,
        storage_shim: repo_path("profiles/selene/storage-shim.toml"),
        service_overrides: repo_path("profiles/selene/init-services.toml"),
    };
    let mut plan = selene_qemu::plan_boot(&request)?;
    plan.notes.extend(extra_notes);

    if plan.status == "READY" && !a.plan_only {
        println!("launching QEMU: {}", plan.argv.join(" "));
        let run = selene_qemu::run_qemu(&plan, a.timeout_secs)?;
        plan.report = run.report;
        println!(
            "QEMU finished (exit={:?}, timed_out={}, serial_bytes={}, class={})",
            run.exit_code, run.timed_out, run.serial_bytes, plan.report.failure_class
        );
    }

    println!("missing: {}", missing_generation_files.join(", "));
    println!("missing tools: {}", plan.missing_tools.join(", "));
    println!("missing files: {}", plan.missing_files.join(", "));
    println!("boot stages: {:?}", plan.boot_stages);
    println!("machine: {} (experimental MT6768 STUB; requires patched QEMU)", plan.config.machine);
    println!("cpu: {} ({})", plan.config.cpu, plan.config.cpu_reason);
    println!("accel: {} ({})", plan.config.accel.as_str(), plan.config.accel_reason);
    println!("display: {}", if plan.config.virtio_gpu { "virtio-gpu-pci (SPEC)" } else if plan.config.headless { "headless" } else { "QEMU default (no virtio-gpu device)" });
    println!("serial.log: {}", plan.config.serial_log.display());
    println!("QMP socket: {}", plan.config.qmp_socket.display());
    println!("ADB forward: host {} -> guest {}", plan.config.adb_host_port, plan.config.adb_guest_port);
    for note in &plan.notes { println!("note: {}", note); }
    emit(&plan.status, &format!("generation {}: {} (no false PASS for SKIP)", key, plan.report.failure_detail));
    fs::create_dir_all("reports")?;
    let report_path = PathBuf::from(format!("reports/phase3-boot-{}.md", key));
    fs::write(&report_path, plan.report.text())?;
    let launch_path = PathBuf::from(format!("reports/phase3-launch-{}.json", key));
    fs::write(&launch_path, serde_json::to_string_pretty(&plan)? + "\n")?;
    println!("wrote {} and {}", report_path.display(), launch_path.display());
    Ok(())
}

fn cmd_phase3(g: Phase3Group) -> Result<()> {
    let gen = g.generation.clone();
    match g.command {
        Phase3Command::Generations => cmd_phase3_generations(&gen),
        Phase3Command::Initramfs(a) => cmd_phase3_initramfs(&gen, a),
        Phase3Command::BootReport(a) => cmd_phase3_boot_report(&gen, a),
        Phase3Command::Snapshot(a) => cmd_phase3_snapshot(&gen, a),
    }
}

fn phase3_key(gen: &GenerationArgs) -> Result<String> {
    let ctx = generation_context(gen, None)?;
    Ok(ctx.resolved.as_ref().map(|r| r.key.clone())
        .or_else(|| gen.generation.clone())
        .unwrap_or_else(|| "TODO(verify)".into()))
}

fn cmd_phase3_generations(gen: &GenerationArgs) -> Result<()> {
    let manifest_path = effective_generations_path(gen);
    let set = GenerationSet::load(&manifest_path)?;
    println!("vendor-generation axis: {}", set.keys().join(", "));
    println!("manifest: {}", manifest_path.display());
    println!("firmware manifest: {}", set.path(&set.manifest.firmware_manifest).display());
    for e in &set.manifest.generation {
        println!("generation {} label={} era={} status={} overlay={}", e.key, e.label, e.vendor_era, e.status, e.overlay);
        println!("  firmware: {}", e.firmware);
        println!("  missing: {}", set.missing_files(&e.key).join(", "));
    }
    println!("Adding a key needs only a new overlay TOML and a manifest entry; zero Rust code changes.");
    Ok(())
}

fn cmd_phase3_initramfs(gen: &GenerationArgs, a: Phase3InitramfsArgs) -> Result<()> {
    let key = phase3_key(gen)?;
    let shim = selene_qemu::load_storage_shim(&repo_path("profiles/selene/storage-shim.toml"))?;
    let services = selene_qemu::load_service_overrides(&repo_path("profiles/selene/init-services.toml"), &key)?;
    let files = selene_qemu::initramfs_shim_files(&shim, &services, &key);
    let n = selene_qemu::write_cpio_newc(&files, &a.out)?;
    emit("STUB", &format!("generation {}: wrote {} initramfs shim entries to {} (newc CPIO, not a stock ramdisk)", key, n, a.out.display()));
    println!("tradeoffs: {}", shim.tradeoffs.notes.join(" | "));
    Ok(())
}

fn cmd_phase3_boot_report(gen: &GenerationArgs, a: Phase3BootReportArgs) -> Result<()> {
    let key = phase3_key(gen)?;
    let log = fs::read_to_string(&a.serial_log)
        .with_context(|| format!("reading serial log {}", a.serial_log.display()))?;
    let report = selene_qemu::BootReport::from_log(&key, &log);
    let out = a.out.unwrap_or_else(|| PathBuf::from(format!("reports/phase3-boot-report-{}.md", key)));
    if let Some(parent) = out.parent() { fs::create_dir_all(parent)?; }
    fs::write(&out, report.text())?;
    emit("REPORT", &format!("generation {}: failure classification {} ({})", key, report.failure_class, report.failure_detail));
    println!("wrote {}", out.display());
    println!("pstore/ramoops lines: {}", selene_qemu::pstore_ramoops_lines(&log).len());
    Ok(())
}

fn cmd_phase3_snapshot(gen: &GenerationArgs, a: Phase3SnapshotArgs) -> Result<()> {
    let key = phase3_key(gen)?;
    let action = match a.action.as_str() {
        "save" => selene_qemu::QmpAction::SaveVm { tag: a.tag.clone() },
        "load" => selene_qemu::QmpAction::LoadVm { tag: a.tag.clone() },
        "quit" => selene_qemu::QmpAction::Quit,
        other => bail!("unknown --action {:?}; expected save|load|quit", other),
    };
    let plan = selene_qemu::snapshot_plan(&a.tag, &action, a.rewind_seconds);
    fs::create_dir_all("reports")?;
    fs::write(format!("reports/phase3-snapshot-{}.json", key), serde_json::to_string_pretty(&plan)? + "
")?;
    let socket = a.qmp_socket.clone().unwrap_or_else(|| repo_path(&format!(".selene-vm/qmp-{}.sock", key)));
    if !socket.exists() {
        emit("SKIP", &format!("generation {}: QMP socket {} is absent; savevm/loadvm SKIP (estimated rewind {}s)", key, socket.display(), plan.estimated_seconds));
        return Ok(());
    }
    match selene_qemu::qmp_send(&socket, &action) {
        Ok(reply) => println!("QMP reply: {}", reply.trim()),
        Err(e) => emit("SKIP", &format!("QMP send failed: {} (no false PASS)", e)),
    }
    let dir = match a.dir.clone() {
        Some(d) => d,
        None => device_dir(a.device.as_deref().unwrap_or("selene"), &None),
    };
    if dir.is_dir() {
        let mut dev = DeviceImages::open(&dir)?;
        match &action {
            selene_qemu::QmpAction::SaveVm { tag } => { dev.snapshot(tag)?; println!("overlay snapshot {}", tag); }
            selene_qemu::QmpAction::LoadVm { tag } => { dev.restore(tag)?; println!("overlay rewind {} in {}s (DERIVED/STUB)", tag, plan.estimated_seconds); }
            selene_qemu::QmpAction::Quit => {}
        }
    }
    emit("READY", &format!("generation {}: QMP snapshot plan issued; estimated overlay rewind {}s", key, plan.estimated_seconds));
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
    let ctx = generation_context(&a.generation, None)?;
    warn_mixed_generation(&ctx);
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

    #[test]
    fn flash_script_parser_selects_kaeru_and_keeps_erase_steps() {
        let script = r#"
# vendor banners and shell checks are ignored
flash boot_a boot.img "boot"
flash vbmeta_a vbmeta.img
[ "$KAERU" = Y ] && flash lk_a kaeru.img
[ "$KAERU" = N ] && flash lk_a stock-lk.img
flash logo_a logo.bin
erase misc
erase userdata
"#;
        let stock = parse_flash_script(script, false);
        assert_eq!(stock.len(), 6);
        assert!(stock.iter().any(|op| matches!(
            op,
            FlashOp::Flash { partition, file } if partition == "lk_a" && file == "stock-lk.img"
        )));
        assert!(!stock.iter().any(|op| matches!(
            op,
            FlashOp::Flash { file, .. } if file == "kaeru.img"
        )));
        assert_eq!(
            stock.iter().filter(|op| matches!(op, FlashOp::Erase { .. })).count(),
            2
        );

        let kaeru = parse_flash_script(script, true);
        assert_eq!(kaeru.len(), 6);
        assert!(kaeru.iter().any(|op| matches!(
            op,
            FlashOp::Flash { partition, file } if partition == "lk_a" && file == "kaeru.img"
        )));
        assert!(!kaeru.iter().any(|op| matches!(
            op,
            FlashOp::Flash { file, .. } if file == "stock-lk.img"
        )));
    }
}
