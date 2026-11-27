//! `selene-qemu` — Phase 3 aarch64 QEMU `selene` launch glue.
//!
//! This crate is deliberately data-driven. Generation keys (`r`, `s`, or a
//! future `t`) are strings from TOML; Rust code never branches on those letters.
//! The patched QEMU `selene` machine model, storage shim, service overrides,
//! and the initramfs are labelled `STUB`/`SPEC`. Real boot.img payloads are
//! `EXACT` bytes from `FIRMWARE:<generation>`; anything the DTB header does not
//! expose remains `TODO(verify)`. Missing host tools produce `SKIP`, never a
//! false `PASS`.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as FmtWrite;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::time::Duration;

pub const PHASE: u8 = 3;
pub const FIDELITY: &str = "UNSUPPORTED";
pub const FID_STUB: &str = "STUB";
pub const FID_FAITHFUL: &str = "FAITHFUL";
pub const FID_EXACT: &str = "EXACT";
pub const FID_UNSUPPORTED: &str = "UNSUPPORTED";
pub const PROV_DERIVED: &str = "DERIVED";
pub const PROV_TODO_VERIFY: &str = "TODO(verify)";
pub const REQUIRED_HOST_TOOLS: [&str; 4] = ["qemu-system-aarch64", "dtc", "fastboot", "adb"];

/// Legacy Phase 1/2 status object. The implementation below is Phase 3, but
/// this keeps the old status API and its explicit honesty warning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhaseStatus {
    pub crate_name: &'static str,
    pub phase: u8,
    pub fidelity: &'static str,
    pub note: &'static str,
}

pub fn status() -> PhaseStatus {
    PhaseStatus {
        crate_name: "selene-qemu",
        phase: PHASE,
        fidelity: FIDELITY,
        note: "TODO(verify): patched QEMU selene machine/subsystems are STUB/SPEC, not complete MediaTek hardware; missing tools SKIP",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BootMode {
    Bootloader,
    Fastbootd,
    Recovery,
    Android,
}

impl BootMode {
    pub fn parse(s: &str) -> Result<Self> {
        match s.to_ascii_lowercase().as_str() {
            "bootloader" => Ok(BootMode::Bootloader),
            "fastbootd" => Ok(BootMode::Fastbootd),
            "recovery" => Ok(BootMode::Recovery),
            "android" => Ok(BootMode::Android),
            other => bail!("unknown --mode {:?}; expected bootloader|fastbootd|recovery|android", other),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            BootMode::Bootloader => "bootloader",
            BootMode::Fastbootd => "fastbootd",
            BootMode::Recovery => "recovery",
            BootMode::Android => "android",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SelinuxMode {
    Permissive,
    Enforcing,
}

impl SelinuxMode {
    pub fn parse(s: &str) -> Result<Self> {
        match s.to_ascii_lowercase().as_str() {
            "permissive" => Ok(SelinuxMode::Permissive),
            "enforcing" => Ok(SelinuxMode::Enforcing),
            other => bail!("unknown SELinux mode {:?}; expected permissive|enforcing", other),
        }
    }
    pub fn cmdline(self) -> &'static str {
        match self {
            SelinuxMode::Permissive => "androidboot.selinux=permissive",
            SelinuxMode::Enforcing => "androidboot.selinux=enforcing",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostAccel {
    Kvm,
    Hvf,
    Tcg,
}

impl HostAccel {
    pub fn as_str(self) -> &'static str {
        match self {
            HostAccel::Kvm => "kvm",
            HostAccel::Hvf => "hvf",
            HostAccel::Tcg => "tcg",
        }
    }

    /// QEMU's `-accel` argument. TCG uses MTTCG (multi-thread TCG) so a
    /// cross-arch guest still gets all host cores instead of one TCG thread.
    pub fn qemu_arg(self) -> &'static str {
        match self {
            HostAccel::Kvm => "kvm",
            HostAccel::Hvf => "hvf",
            HostAccel::Tcg => "tcg,thread=multi",
        }
    }
}

/// Explicit accelerator request from `--accel`. `Auto` prefers native
/// acceleration and falls back to MTTCG; an explicit `kvm`/`hvf` never lies by
/// silently falling back when the host cannot provide it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RequestedAccel {
    Auto,
    Tcg,
    Kvm,
    Hvf,
}

impl RequestedAccel {
    pub fn parse(s: &str) -> Result<Self> {
        match s.to_ascii_lowercase().as_str() {
            "auto" => Ok(RequestedAccel::Auto),
            "tcg" => Ok(RequestedAccel::Tcg),
            "kvm" => Ok(RequestedAccel::Kvm),
            "hvf" => Ok(RequestedAccel::Hvf),
            other => bail!("unknown --accel {:?}; expected auto|tcg|kvm|hvf", other),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            RequestedAccel::Auto => "auto",
            RequestedAccel::Tcg => "tcg",
            RequestedAccel::Kvm => "kvm",
            RequestedAccel::Hvf => "hvf",
        }
    }
}

/// Resolve an accelerator without spawning QEMU. Kept separate from the
/// process environment so the matrix can be unit-tested.
pub fn accel_for(
    os: &str,
    arch: &str,
    requested: Option<RequestedAccel>,
    no_kvm: bool,
) -> Result<(HostAccel, String)> {
    let req = requested.unwrap_or(RequestedAccel::Auto);
    if no_kvm && matches!(req, RequestedAccel::Kvm | RequestedAccel::Hvf) {
        bail!("--no-kvm conflicts with --accel {}; choose one", req.as_str());
    }
    let native = if arch == "aarch64" && os == "linux" {
        Some(HostAccel::Kvm)
    } else if arch == "aarch64" && os == "macos" {
        Some(HostAccel::Hvf)
    } else {
        None
    };
    match req {
        RequestedAccel::Tcg => Ok((
            HostAccel::Tcg,
            "DERIVED: --accel tcg requested; QEMU MTTCG uses all host threads".into(),
        )),
        RequestedAccel::Kvm if native == Some(HostAccel::Kvm) => Ok((
            HostAccel::Kvm,
            "DERIVED: host is linux/aarch64; KVM native acceleration used".into(),
        )),
        RequestedAccel::Kvm => bail!(
            "--accel kvm needs a Linux aarch64 host (this host is {}/{})",
            os,
            arch
        ),
        RequestedAccel::Hvf if native == Some(HostAccel::Hvf) => Ok((
            HostAccel::Hvf,
            "DERIVED: host is macOS/aarch64; Hypervisor.framework (HVF) native acceleration used".into(),
        )),
        RequestedAccel::Hvf => bail!(
            "--accel hvf needs a macOS aarch64 host (this host is {}/{})",
            os,
            arch
        ),
        RequestedAccel::Auto => {
            if no_kvm {
                return Ok((
                    HostAccel::Tcg,
                    "DERIVED: --no-kvm requested; QEMU MTTCG uses all host threads".into(),
                ));
            }
            if let Some(a) = native {
                let reason = match a {
                    HostAccel::Kvm => "DERIVED: host is linux/aarch64; KVM auto-selected",
                    HostAccel::Hvf => "DERIVED: host is macOS/aarch64; HVF auto-selected",
                    HostAccel::Tcg => unreachable!(),
                };
                Ok((a, reason.into()))
            } else {
                Ok((
                    HostAccel::Tcg,
                    format!(
                        "DERIVED: host is {}/{}; native aarch64 KVM/HVF is unavailable, QEMU MTTCG used (emulation, not hardware acceleration)",
                        os, arch
                    ),
                ))
            }
        }
    }
}

pub fn host_accel(no_kvm: bool) -> (HostAccel, String) {
    accel_for(
        std::env::consts::OS,
        std::env::consts::ARCH,
        None,
        no_kvm,
    )
    .unwrap_or((HostAccel::Tcg, "DERIVED: forced fallback to QEMU MTTCG".into()))
}

/// Accelerators actually compiled into the installed `qemu-system-aarch64`.
/// An empty vector means the binary could not be queried; callers then keep
/// the resolved default instead of claiming conformance.
pub fn qemu_accelerators() -> Vec<String> {
    let output = match ProcessCommand::new("qemu-system-aarch64")
        .arg("-accel")
        .arg("help")
        .output()
    {
        Ok(o) => o,
        Err(_) => return Vec::new(),
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut found = Vec::new();
    let mut after_header = false;
    for line in text.lines() {
        if line.contains("Accelerators supported") {
            after_header = true;
            continue;
        }
        if after_header {
            let name = line.trim();
            if !name.is_empty() {
                found.push(name.to_string());
            }
        }
    }
    found
}

/// Machine models actually compiled into the installed `qemu-system-aarch64`.
/// An empty vector means the query failed; callers must then state that the
/// patched QEMU binary is required instead of claiming `selene` support.
pub fn qemu_machines() -> Vec<String> {
    let output = match ProcessCommand::new("qemu-system-aarch64")
        .arg("-M")
        .arg("help")
        .output()
    {
        Ok(o) => o,
        Err(_) => return Vec::new(),
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut found = Vec::new();
    let mut after_header = false;
    for line in text.lines() {
        if line.to_ascii_lowercase().contains("supported machines are") {
            after_header = true;
            continue;
        }
        if !after_header {
            continue;
        }
        let name = line.split_whitespace().next().unwrap_or("").trim_matches(',');
        if !name.is_empty() {
            found.push(name.to_string());
        }
    }
    found
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolStatus {
    pub name: String,
    pub path: Option<PathBuf>,
}

pub fn tool_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if fs::metadata(&candidate).ok()?.permissions().mode() & 0o111 != 0 {
                    return Some(candidate);
                }
            }
            #[cfg(not(unix))]
            return Some(candidate);
        }
    }
    None
}

pub fn host_tool_status() -> Vec<ToolStatus> {
    REQUIRED_HOST_TOOLS.iter().map(|n| ToolStatus { name: n.to_string(), path: tool_path(n) }).collect()
}

pub fn missing_host_tools() -> Vec<String> {
    host_tool_status().into_iter().filter(|t| t.path.is_none()).map(|t| t.name).collect()
}

/// Data-driven classification: a generation manifest may name a host tool in
/// `required_files`; that item belongs in the missing-tools list, not in the
/// missing-files list. It is never silently removed from the SKIP report.
pub fn is_host_tool(name: &str) -> bool {
    REQUIRED_HOST_TOOLS.iter().any(|tool| *tool == name)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QemuConfig {
    pub generation: String,
    pub machine: String,
    pub cpu: String,
    pub cpu_reason: String,
    pub smp: usize,
    pub memory_mb: u64,
    pub kernel: PathBuf,
    pub initrd: PathBuf,
    pub dtb: Option<PathBuf>,
    pub disk: PathBuf,
    pub append: String,
    pub serial_log: PathBuf,
    pub qmp_socket: PathBuf,
    pub adb_host_port: u16,
    pub adb_guest_port: u16,
    pub headless: bool,
    pub no_kvm: bool,
    /// Resolved accelerator passed to `-accel`. Native KVM/HVF is used only
    /// where the host can provide it; cross-arch hosts get MTTCG explicitly.
    pub accel: HostAccel,
    pub accel_reason: String,
    pub gdb: bool,
    pub trace: Option<String>,
    pub selinux: SelinuxMode,
    pub virtio_gpu: bool,
    pub fidelity: String,
    pub provenance: String,
}

impl Default for QemuConfig {
    fn default() -> Self {
        QemuConfig {
            generation: "TODO(verify)".into(),
            machine: "selene".into(),
            cpu: "cortex-a76".into(),
            cpu_reason: "The experimental QEMU selene machine supports cortex-a76 as a big-core stand-in; the real DTB has A55 little and A75 big cores. A76 is a newer functional model, not an A75/A55 big.LITTLE reproduction; no cycle or errata fidelity is claimed.".into(),
            smp: 4,
            memory_mb: 1024,
            kernel: PathBuf::from("TODO(verify)"),
            initrd: PathBuf::from("TODO(verify)"),
            dtb: None,
            disk: PathBuf::from("TODO(verify)"),
            append: "earlycon=uart8250,mmio32,0x11002000 console=ttyS0,921600n1 root=/dev/ram init=/system/bin/init androidboot.slot_suffix=_a".into(),
            serial_log: PathBuf::from("serial.log"),
            qmp_socket: PathBuf::from(".selene-vm/qmp.sock"),
            adb_host_port: 5555,
            adb_guest_port: 5555,
            headless: true,
            no_kvm: false,
            accel: HostAccel::Tcg,
            accel_reason: "DERIVED: default QEMU MTTCG (no host requested)".into(),
            gdb: false,
            trace: None,
            selinux: SelinuxMode::Permissive,
            virtio_gpu: false,
            fidelity: FID_STUB.into(),
            provenance: PROV_DERIVED.into(),
        }
    }
}

impl QemuConfig {
    pub fn full_append(&self) -> String {
        let mut s = self.append.clone();
        let mode = format!("androidboot.selene_vm_mode={}", "phase3");
        if !s.contains("androidboot.selinux=") {
            s.push(' ');
            s.push_str(self.selinux.cmdline());
        }
        if !s.contains("androidboot.selene_vm_mode=") {
            s.push(' ');
            s.push_str(&mode);
        }
        s
    }

    pub fn argv(&self) -> Vec<String> {
        let mut a = vec![
            "qemu-system-aarch64".to_string(),
            "-M".into(), self.machine.clone(),
            "-cpu".into(), self.cpu.clone(),
            "-accel".into(), self.accel.qemu_arg().into(),
            "-smp".into(), self.smp.to_string(),
            "-m".into(), self.memory_mb.to_string(),
            "-kernel".into(), self.kernel.display().to_string(),
            "-initrd".into(), self.initrd.display().to_string(),
        ];
        if let Some(dtb) = &self.dtb {
            a.push("-dtb".into());
            a.push(dtb.display().to_string());
        }
        a.extend([
            "-append".into(), self.full_append(),
            "-drive".into(), format!("file={},format=raw,if=virtio,cache=none", self.disk.display()),
            "-netdev".into(), format!("user,id=net0,hostfwd=tcp::{}-:{}", self.adb_host_port, self.adb_guest_port),
            "-device".into(), "virtio-net-device,netdev=net0".into(),
            "-serial".into(), format!("file:{}", self.serial_log.display()),
            "-qmp".into(), format!("unix:{},server,nowait", self.qmp_socket.display()),
            "-monitor".into(), "none".into(),
            "-nodefaults".into(),
        ]);
        if self.headless {
            a.push("-display".into());
            a.push("none".into());
            a.push("-nographic".into());
        }
        if self.gdb {
            a.push("-gdb".into());
            a.push("tcp::1234".into());
            a.push("-S".into());
        }
        if let Some(events) = &self.trace {
            a.push("-trace".into());
            a.push(format!("events={}", events));
        }
        if self.virtio_gpu {
            a.push("-device".into());
            a.push("virtio-gpu-pci".into());
        }
        a
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BootStage {
    DirectKernel,
    MinimalBootloader,
    Userspace,
}

pub fn boot_stages(mode: BootMode, kernel_only: bool) -> Vec<BootStage> {
    let mut v = vec![BootStage::DirectKernel];
    if !kernel_only {
        v.push(BootStage::MinimalBootloader);
        v.push(BootStage::Userspace);
        if mode == BootMode::Fastbootd {
            v.push(BootStage::Userspace);
        }
    }
    v
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootPayloads {
    pub bootimg: PathBuf,
    pub kernel: PathBuf,
    pub initrd: PathBuf,
    pub dtb: Option<PathBuf>,
    pub cmdline: PathBuf,
    pub cmdline_text: String,
    pub kernel_size: usize,
    pub ramdisk_size: usize,
    pub dtb_size: usize,
    pub kernel_decompressed: bool,
    pub fidelity: String,
    pub provenance: String,
}

fn try_gunzip_kernel(gz_path: &Path, img_path: &Path) -> bool {
    if tool_path("gzip").is_none() {
        return false;
    }
    let out = match ProcessCommand::new("gzip").args(["-dc"]).arg(gz_path).output() {
        Ok(o) if !o.stdout.is_empty() => {
            let stderr = String::from_utf8_lossy(&o.stderr);
            // boot.img payloads are padded to a page boundary after the gzip
            // stream. gzip returns 2 for that trailing padding but still emits
            // the complete decompressed image; accept it only when the arm64
            // Image magic is present at the documented offset.
            let padding_only = o.status.code() == Some(2)
                && stderr.contains("trailing garbage ignored");
            if !o.status.success() && !padding_only {
                return false;
            }
            o.stdout
        }
        _ => return false,
    };
    if out.len() < 64 || &out[56..60] != b"ARMd" {
        return false;
    }
    fs::write(img_path, &out).is_ok()
}

pub fn extract_boot_payloads_bytes(
    data: &[u8],
    source_label: &Path,
    generation: &str,
    out_dir: &Path,
) -> Result<BootPayloads> {
    let img = selene_bootimg::parse_auto(data)
        .with_context(|| format!("parsing boot.img {}", source_label.display()))?;
    fs::create_dir_all(out_dir)?;
    let kernel_raw = out_dir.join("kernel.gz");
    let kernel_img = out_dir.join("kernel.img");
    let initrd = out_dir.join("ramdisk.cpio.gz");
    let cmdline = out_dir.join("cmdline.txt");
    fs::write(&kernel_raw, &img.kernel)?;
    fs::write(&initrd, &img.ramdisk)?;
    fs::write(&cmdline, img.cmdline.clone() + "\n")?;

    let is_gzip = img.kernel.starts_with(&[0x1f, 0x8b]);
    let kernel_decompressed = if is_gzip {
        try_gunzip_kernel(&kernel_raw, &kernel_img)
    } else {
        false
    };
    let kernel = if kernel_decompressed { kernel_img } else { kernel_raw };

    let (dtb, dtb_size) = if img.dtb.is_empty() {
        (None, 0)
    } else {
        let fdt = selene_bootimg::android_dt_fdt_blob(&img.dtb)
            .context("splitting the Android DT table from boot.img")?;
        let dtb_path = out_dir.join("dtb.img");
        fs::write(&dtb_path, &fdt)?;
        (Some(dtb_path), fdt.len())
    };

    let payloads = BootPayloads {
        bootimg: source_label.to_path_buf(),
        kernel,
        initrd,
        dtb,
        cmdline,
        cmdline_text: img.cmdline.clone(),
        kernel_size: img.kernel.len(),
        ramdisk_size: img.ramdisk.len(),
        dtb_size,
        kernel_decompressed,
        fidelity: FID_EXACT.into(),
        provenance: format!("FIRMWARE:{} ({}:header/payload)", generation, source_label.display()),
    };
    fs::write(out_dir.join("payloads.json"), serde_json::to_string_pretty(&payloads)? + "\n")?;
    Ok(payloads)
}

pub fn extract_boot_payloads(bootimg: &Path, generation: &str, out_dir: &Path) -> Result<BootPayloads> {
    let data = fs::read(bootimg).with_context(|| format!("reading boot.img {}", bootimg.display()))?;
    extract_boot_payloads_bytes(&data, bootimg, generation, out_dir)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecompileStatus {
    pub dts: PathBuf,
    pub decompiler: String,
    pub fidelity: String,
    pub status: String,
    pub reason: String,
}

pub fn decompile_dtb(dtb: &Path, generation: &str, out: &Path) -> Result<DecompileStatus> {
    if let Some(parent) = out.parent() { fs::create_dir_all(parent)?; }
    if tool_path("dtc").is_none() {
        let status = DecompileStatus {
            dts: out.to_path_buf(),
            decompiler: "dtc".into(),
            fidelity: FID_UNSUPPORTED.into(),
            status: "SKIP".into(),
            reason: "TODO(verify): dtc is missing; no EXACT dtc decompile claimed".into(),
        };
        fs::write(out, format!("/* SKIP: FIRMWARE:{}; dtc missing; use reports/{}-dtb.dts STUB fallback */\n", generation, generation))?;
        return Ok(status);
    }
    let output = std::process::Command::new("dtc")
        .args(["-I", "dtb", "-O", "dts", "-o"])
        .arg(out)
        .arg(dtb)
        .output()
        .context("running dtc")?;
    if !output.status.success() {
        bail!("dtc failed for {}: {}", dtb.display(), String::from_utf8_lossy(&output.stderr));
    }
    Ok(DecompileStatus {
        dts: out.to_path_buf(),
        decompiler: "dtc".into(),
        fidelity: FID_FAITHFUL.into(),
        status: "PASS".into(),
        reason: format!("FIRMWARE:{} ({}:dtb)", generation, dtb.display()),
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageShimConfig {
    pub storage: StorageSection,
    pub by_name: BTreeMap<String, String>,
    pub ab: AbSection,
    pub tradeoffs: Tradeoffs,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageSection {
    pub backend: String,
    pub device: String,
    pub partition_table: String,
    pub fidelity: String,
    pub provenance: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AbSection {
    pub active_slot: String,
    pub slot_count: u32,
    pub suffixes: Vec<String>,
    pub create_unsuffixed_alias_for_active_slot: bool,
    pub provenance: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tradeoffs {
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServiceFile {
    pub version: u32,
    pub source: String,
    pub service: Vec<ServiceOverride>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServiceOverride {
    pub generation: String,
    pub name: String,
    pub action: String,
    pub reason: String,
}

pub fn load_storage_shim(path: &Path) -> Result<StorageShimConfig> {
    let text = fs::read_to_string(path).with_context(|| format!("reading storage shim {}", path.display()))?;
    toml::from_str(&text).with_context(|| format!("parsing storage shim {}", path.display()))
}

pub fn load_service_overrides(path: &Path, generation: &str) -> Result<Vec<ServiceOverride>> {
    let text = fs::read_to_string(path).with_context(|| format!("reading service overrides {}", path.display()))?;
    let file: ServiceFile = toml::from_str(&text).with_context(|| format!("parsing service overrides {}", path.display()))?;
    Ok(file.service.into_iter().filter(|s| s.generation == generation).collect())
}

pub fn initrc_override(services: &[ServiceOverride], generation: &str) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# selene-vm generated init.rc override; generation {}", generation);
    let _ = writeln!(s, "# Fidelity: STUB. Provenance: DERIVED (TOML service override list).");
    let _ = writeln!(s, "on early-init");
    let _ = writeln!(s, "    mkdir /dev/block 0755 root root");
    let _ = writeln!(s, "    mkdir /dev/block/by-name 0755 root root");
    let _ = writeln!(s, "    exec u:r:init:s0 root root -- /system/bin/sh /selene-storage.sh");
    let _ = writeln!(s, "");
    for svc in services {
        let safe = svc.name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect::<String>();
        match svc.action.as_str() {
            "disable" => {
                let _ = writeln!(s, "service selene_disable_{} /system/bin/true", safe);
                let _ = writeln!(s, "    disabled");
                let _ = writeln!(s, "    oneshot");
                let _ = writeln!(s, "    # STUB: {} ({})", svc.name, svc.reason);
            }
            "stub" => {
                let _ = writeln!(s, "service selene_stub_{} /system/bin/sh -c \"echo selene stub {}\"", safe, safe);
                let _ = writeln!(s, "    oneshot");
                let _ = writeln!(s, "    # STUB: {} ({})", svc.name, svc.reason);
            }
            other => {
                let _ = writeln!(s, "# TODO(verify): unknown action {} for {}", other, svc.name);
            }
        }
        let _ = writeln!(s, "");
    }
    s
}

pub fn storage_shim_script(storage: &StorageShimConfig, generation: &str) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "#!/system/bin/sh");
    let _ = writeln!(s, "# Fidelity: STUB. Provenance: {}.", storage.storage.provenance);
    let _ = writeln!(s, "# Generation: {}. Backend: {} ({}).", generation, storage.storage.backend, storage.storage.device);
    let _ = writeln!(s, "mkdir -p /dev/block/by-name");
    let _ = writeln!(s, "for uevent in /sys/block/vda/vda*/uevent; do");
    let _ = writeln!(s, "    [ -r \"$uevent\" ] || continue");
    let _ = writeln!(s, "    part=$(basename \"$(dirname \"$uevent\")\")");
    let _ = writeln!(s, "    name=$(grep PARTNAME= \"$uevent\" | cut -d= -f2)");
    let _ = writeln!(s, "    [ -n \"$name\" ] || continue");
    let _ = writeln!(s, "    ln -sf \"/dev/$part\" \"/dev/block/by-name/$name\"");
    let _ = writeln!(s, "    case \"$name\" in");
    for suffix in &storage.ab.suffixes {
        let _ = writeln!(s, "        *{}) base=${{name%{}}}; ln -sf \"/dev/$part\" \"/dev/block/by-name/$base\";;", suffix, suffix);
    }
    let _ = writeln!(s, "    esac");
    let _ = writeln!(s, "done");
    let _ = writeln!(s, "# Explicit names from profiles/selene/storage-shim.toml, if GPT labels are absent:");
    for (name, label) in &storage.by_name {
        let _ = writeln!(s, "[ -e \"/dev/block/by-name/{}\" ] || echo TODO(verify): missing {} link for {}", label, name, label);
    }
    let _ = writeln!(s, "if [ -x /init.stock ]; then exec /init.stock \"$@\"; fi");
    let _ = writeln!(s, "if [ -x /system/bin/init ]; then exec /system/bin/init \"$@\"; fi");
    let _ = writeln!(s, "echo 'selene-vm: FATAL: no stock init found; ADB is unreachable'");
    let _ = writeln!(s, "exec /system/bin/sh");
    s
}

pub fn initramfs_shim_files(storage: &StorageShimConfig, services: &[ServiceOverride], generation: &str) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    files.insert("init".to_string(), storage_shim_script(storage, generation).into_bytes());
    files.insert("selene-storage.sh".to_string(), storage_shim_script(storage, generation).into_bytes());
    files.insert("selene-init.rc".to_string(), initrc_override(services, generation).into_bytes());
    let mut notes = String::new();
    let _ = writeln!(notes, "selene-vm tiny initramfs shim");
    let _ = writeln!(notes, "generation: {}", generation);
    let _ = writeln!(notes, "fidelity: STUB");
    let _ = writeln!(notes, "provenance: DERIVED (QEMU virtio-blk + REF-DUMP-1 A/B suffixes)");
    for t in &storage.tradeoffs.notes {
        let _ = writeln!(notes, "tradeoff: {}", t);
    }
    files.insert("README.selene".to_string(), notes.into_bytes());
    files
}

/// Non-destructive overlay files for a real Android `boot.img` ramdisk.
/// Never replaces `/init` so the flashed ROM/kernel's compiled
/// `first_stage_init` stays intact while adding virtio-blk `by-name` & `.rc`
/// hooks.
pub fn initramfs_overlay_files(
    storage: &StorageShimConfig,
    services: &[ServiceOverride],
    generation: &str,
) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let script = storage_shim_script(storage, generation).into_bytes();
    let rc = initrc_override(services, generation).into_bytes();
    files.insert("selene-storage.sh".to_string(), script.clone());
    files.insert("first_stage_ramdisk/selene-storage.sh".to_string(), script);
    files.insert("selene-init.rc".to_string(), rc.clone());
    files.insert("system/etc/init/selene-vm.rc".to_string(), rc);
    files.insert(
        "README.selene".to_string(),
        format!("selene-vm non-destructive ramdisk overlay (generation {})\n", generation)
            .into_bytes(),
    );
    files
}

fn cpio_newc_bytes(files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut ino = 1u32;
    for (name, data) in files {
        let name = name.trim_start_matches('/');
        let name_bytes = format!("{}\0", name).into_bytes();
        let check = crc32fast::hash(data);
        let header = cpio_header(ino, 0o100755, data.len(), name_bytes.len(), check);
        buf.extend_from_slice(header.as_bytes());
        buf.extend_from_slice(&name_bytes);
        pad4(&mut buf);
        buf.extend_from_slice(data);
        pad4(&mut buf);
        ino += 1;
    }
    let trailer_name = b"TRAILER!!!\0";
    let header = cpio_header(ino, 0, 0, trailer_name.len(), 0);
    buf.extend_from_slice(header.as_bytes());
    buf.extend_from_slice(trailer_name);
    pad4(&mut buf);
    buf
}

fn maybe_gzip_bytes(raw: &[u8]) -> Vec<u8> {
    if tool_path("gzip").is_none() {
        return raw.to_vec();
    }
    use std::process::{Command, Stdio};
    let mut child = match Command::new("gzip")
        .args(["-c"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return raw.to_vec(),
    };
    if let Some(mut stdin) = child.stdin.take() {
        if stdin.write_all(raw).is_err() {
            return raw.to_vec();
        }
    }
    match child.wait_with_output() {
        Ok(o) if o.status.success() && !o.stdout.is_empty() => o.stdout,
        _ => raw.to_vec(),
    }
}

/// Concatenate the flashed ROM/kernel ramdisk with a non-destructive overlay
/// CPIO stream (Linux `init/initramfs.c` unpacks multiple concatenated streams).
pub fn build_boot_initrd(
    stock_ramdisk_path: Option<&Path>,
    overlay_files: &BTreeMap<String, Vec<u8>>,
    out_path: &Path,
) -> Result<(PathBuf, bool)> {
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let overlay_raw = cpio_newc_bytes(overlay_files);
    if let Some(stock_path) = stock_ramdisk_path {
        if stock_path.is_file() {
            let stock = fs::read(stock_path)?;
            if !stock.is_empty() {
                let mut combined = stock;
                // Align boundary before appending second initramfs stream.
                while combined.len() % 4 != 0 {
                    combined.push(0);
                }
                let overlay_stream = if combined.starts_with(&[0x1f, 0x8b]) {
                    maybe_gzip_bytes(&overlay_raw)
                } else {
                    overlay_raw
                };
                combined.extend_from_slice(&overlay_stream);
                fs::write(out_path, &combined)?;
                return Ok((out_path.to_path_buf(), true));
            }
        }
    }
    fs::write(out_path, &overlay_raw)?;
    Ok((out_path.to_path_buf(), false))
}

fn cpio_hex(v: u64) -> String {
    format!("{:08x}", v & 0xffff_ffff)
}

fn cpio_header(ino: u32, mode: u32, filesize: usize, namesize: usize, check: u32) -> String {
    let zeros = "00000000";
    format!(
        "070701{}{}{}{}{}{}{}{}{}{}{}{}{}",
        cpio_hex(ino as u64),
        cpio_hex(mode as u64),
        zeros, // uid
        zeros, // gid
        cpio_hex(1),
        zeros, // mtime
        cpio_hex(filesize as u64),
        zeros, // devmajor
        zeros, // devminor
        zeros, // rdevmajor
        zeros, // rdevminor
        cpio_hex(namesize as u64),
        cpio_hex(check as u64),
    )
}

fn pad4(buf: &mut Vec<u8>) {
    while buf.len() % 4 != 0 { buf.push(0); }
}

/// Write a tiny `newc` CPIO archive without any host `cpio` tool. All paths are
/// relative and the archive ends with the `TRAILER!!!` entry. This is a STUB
/// helper; it does not reproduce the stock Android ramdisk.
pub fn write_cpio_newc(files: &BTreeMap<String, Vec<u8>>, out: &Path) -> Result<usize> {
    let mut buf = Vec::new();
    let mut ino = 1u32;
    for (name, data) in files {
        let name = name.trim_start_matches('/');
        let name_bytes = format!("{}\0", name).into_bytes();
        let check = crc32fast::hash(data);
        let header = cpio_header(ino, 0o100755, data.len(), name_bytes.len(), check);
        buf.extend_from_slice(header.as_bytes());
        buf.extend_from_slice(&name_bytes);
        pad4(&mut buf);
        buf.extend_from_slice(data);
        pad4(&mut buf);
        ino += 1;
    }
    let trailer_name = b"TRAILER!!!\0";
    let header = cpio_header(ino, 0, 0, trailer_name.len(), 0);
    buf.extend_from_slice(header.as_bytes());
    buf.extend_from_slice(trailer_name);
    pad4(&mut buf);
    if let Some(parent) = out.parent() { fs::create_dir_all(parent)?; }
    fs::write(out, &buf)?;
    Ok(files.len())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureClass {
    None,
    Skip,
    KernelPanic,
    InitCrashLoop,
    SelinuxDenialStorm,
    MissingPartition,
    AvbFailure,
    AdbUnreachable,
    Unknown,
}

impl std::fmt::Display for FailureClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            FailureClass::None => "NONE",
            FailureClass::Skip => "SKIP",
            FailureClass::KernelPanic => "KERNEL_PANIC",
            FailureClass::InitCrashLoop => "INIT_CRASH_LOOP",
            FailureClass::SelinuxDenialStorm => "SELINUX_DENIAL_STORM",
            FailureClass::MissingPartition => "MISSING_PARTITION",
            FailureClass::AvbFailure => "AVB_FAILURE",
            FailureClass::AdbUnreachable => "ADB_UNREACHABLE",
            FailureClass::Unknown => "UNKNOWN",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineEvent {
    pub name: String,
    pub reached: bool,
    pub evidence: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvcGroup {
    pub source: String,
    pub target: String,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootReport {
    pub generation: String,
    pub status: String,
    pub fidelity: String,
    pub provenance: String,
    pub timeline: Vec<TimelineEvent>,
    pub last_50_relevant_log_lines: Vec<String>,
    pub failure_class: FailureClass,
    pub failure_detail: String,
    pub avc_denials: Vec<AvcGroup>,
    pub missing_tools: Vec<String>,
    pub missing_files: Vec<String>,
    pub notes: Vec<String>,
}

fn relevant(line: &str) -> bool {
    let l = line.to_ascii_lowercase();
    ["linux version", "init:", "zygote", "boot_completed", "sys.boot_completed", "panic", "avc:", "denied", "vbmeta", "avb", "failed to mount", "no such file", "by-name", "adbd", "adb", "fatal", "watchdog", "pstore", "ramoops", "console"].iter().any(|k| l.contains(k))
}

fn timeline_event(log: &str, name: &str, needles: &[&str]) -> TimelineEvent {
    for line in log.lines() {
        let l = line.to_ascii_lowercase();
        if needles.iter().any(|n| l.contains(n)) {
            return TimelineEvent { name: name.to_string(), reached: true, evidence: line.trim().to_string() };
        }
    }
    TimelineEvent { name: name.to_string(), reached: false, evidence: "NOT_REACHED".to_string() }
}

fn field(line: &str, key: &str) -> String {
    let prefix = format!("{}=", key);
    for token in line.split_whitespace() {
        if let Some(v) = token.strip_prefix(prefix.as_str()) {
            return v.trim_matches(|c: char| c == ',' || c == '"').to_string();
        }
    }
    "TODO(verify)".to_string()
}

pub fn group_avc_denials(log: &str) -> Vec<AvcGroup> {
    let mut counts: BTreeMap<(String, String), usize> = BTreeMap::new();
    for line in log.lines() {
        if line.contains("avc:") && line.to_ascii_lowercase().contains("denied") {
            let source = field(line, "scontext");
            let target = field(line, "tcontext");
            *counts.entry((source, target)).or_insert(0) += 1;
        }
    }
    counts.into_iter().map(|((source, target), count)| AvcGroup { source, target, count }).collect()
}

pub fn classify_log(log: &str) -> (FailureClass, String) {
    let lower = log.to_ascii_lowercase();
    let avc = group_avc_denials(log);
    let avc_count: usize = avc.iter().map(|g| g.count).sum();
    if lower.contains("kernel panic") || lower.contains("fatal exception") {
        return (FailureClass::KernelPanic, "kernel panic / fatal exception found in serial log".into());
    }
    if lower.contains("init: service") && (lower.matches("crashed").count() >= 3 || lower.contains("crash loop")) {
        return (FailureClass::InitCrashLoop, "init service crash loop found (three or more crashes)".into());
    }
    if avc_count >= 10 {
        return (FailureClass::SelinuxDenialStorm, format!("{} grouped AVC denials reached the storm threshold", avc_count));
    }
    if (lower.contains("failed to mount") || lower.contains("no such file") || lower.contains("missing partition")) && lower.contains("by-name") {
        return (FailureClass::MissingPartition, "fstab/by-name partition was missing or failed to mount".into());
    }
    if (lower.contains("avb") || lower.contains("vbmeta")) && (lower.contains("fail") || lower.contains("error")) {
        return (FailureClass::AvbFailure, "AVB/vbmeta verification failure found in serial log".into());
    }
    if lower.contains("sys.boot_completed=1") || lower.contains("boot_completed") {
        if lower.contains("adbd") || lower.contains("adb shell") {
            return (FailureClass::None, "boot completed and adbd was reached".into());
        }
        return (FailureClass::AdbUnreachable, "boot completed but adbd was never reached; forwarded ADB will fail".into());
    }
    (FailureClass::Unknown, "no decisive fatal marker; inspect last 50 relevant lines".into())
}

impl BootReport {
    pub fn from_log(generation: &str, log: &str) -> Self {
        let timeline = vec![
            timeline_event(log, "kernel started", &["linux version", "booting linux"]),
            timeline_event(log, "first init", &["init: init first stage", "init: starting", "init:"]),
            timeline_event(log, "mounts done", &["mounts done", "mount_all", "init: mounted"]),
            timeline_event(log, "zygote", &["zygote"]),
            timeline_event(log, "boot completed", &["sys.boot_completed=1", "boot_completed"]),
        ];
        let (failure_class, detail) = classify_log(log);
        let mut timeline = timeline;
        timeline.push(TimelineEvent {
            name: "first fatal".into(),
            reached: failure_class != FailureClass::None && failure_class != FailureClass::Skip,
            evidence: if failure_class == FailureClass::None { "NONE".into() } else { detail.clone() },
        });
        let mut last = log.lines().filter(|l| relevant(l)).map(|l| l.trim().to_string()).collect::<Vec<_>>();
        if last.len() > 50 { last = last.split_off(last.len() - 50); }
        BootReport {
            generation: generation.to_string(),
            status: if failure_class == FailureClass::None { "PASS".into() } else { "FAIL".into() },
            fidelity: FID_FAITHFUL.into(),
            provenance: format!("FIRMWARE:{} (serial.log)", generation),
            timeline,
            last_50_relevant_log_lines: last,
            failure_class,
            failure_detail: detail,
            avc_denials: group_avc_denials(log),
            missing_tools: vec![],
            missing_files: vec![],
            notes: vec!["QEMU selene machine model and init services are STUB/SPEC; only payload bytes are EXACT firmware".into()],
        }
    }

    pub fn skip(generation: &str, missing_tools: Vec<String>, missing_files: Vec<String>) -> Self {
        let detail = format!(
            "SKIP: missing host tools [{}]; missing inputs [{}]",
            missing_tools.join(", "),
            missing_files.join(", ")
        );
        let timeline = ["kernel started", "first init", "mounts done", "zygote", "boot completed", "first fatal"]
            .iter().map(|n| TimelineEvent { name: n.to_string(), reached: false, evidence: "NOT_REACHED".into() }).collect();
        BootReport {
            generation: generation.to_string(),
            status: "SKIP".into(),
            fidelity: FID_UNSUPPORTED.into(),
            provenance: PROV_TODO_VERIFY.into(),
            timeline,
            last_50_relevant_log_lines: vec![],
            failure_class: FailureClass::Skip,
            failure_detail: detail.clone(),
            avc_denials: vec![],
            missing_tools,
            missing_files,
            notes: vec![
                "SKIP is not PASS: no kernel was started, no init log was printed, and no ADB property was read".into(),
                detail,
            ],
        }
    }

    pub fn text(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "# selene-vm Phase 3 boot report");
        let _ = writeln!(s, "");
        let _ = writeln!(s, "- generation: `{}`", self.generation);
        let _ = writeln!(s, "- status: `{}`", self.status);
        let _ = writeln!(s, "- fidelity: `{}`", self.fidelity);
        let _ = writeln!(s, "- provenance: `{}`", self.provenance);
        let _ = writeln!(s, "- failure classification: `{}`", self.failure_class);
        let _ = writeln!(s, "- failure detail: {}", self.failure_detail);
        let _ = writeln!(s, "- missing tools: {}", if self.missing_tools.is_empty() { "none".into() } else { self.missing_tools.join(", ") });
        let _ = writeln!(s, "- missing files: {}", if self.missing_files.is_empty() { "none".into() } else { self.missing_files.join(", ") });
        let _ = writeln!(s, "");
        let _ = writeln!(s, "## Timeline");
        for e in &self.timeline {
            let _ = writeln!(s, "- `{}`: {} — {}", e.name, if e.reached { "REACHED" } else { "NOT_REACHED" }, e.evidence);
        }
        let _ = writeln!(s, "");
        let _ = writeln!(s, "## AVC denial groups");
        if self.avc_denials.is_empty() {
            let _ = writeln!(s, "- none");
        } else {
            for g in &self.avc_denials {
                let _ = writeln!(s, "- {} -> {}: {}", g.source, g.target, g.count);
            }
        }
        let _ = writeln!(s, "");
        let _ = writeln!(s, "## Last 50 relevant log lines");
        if self.last_50_relevant_log_lines.is_empty() {
            let _ = writeln!(s, "- none (SKIP or empty serial.log)");
        } else {
            for line in &self.last_50_relevant_log_lines {
                let _ = writeln!(s, "{}", line);
            }
        }
        let _ = writeln!(s, "");
        let _ = writeln!(s, "## Notes");
        for n in &self.notes { let _ = writeln!(s, "- {}", n); }
        s
    }
}

pub fn pstore_ramoops_lines(log: &str) -> Vec<String> {
    log.lines().filter(|l| {
        let x = l.to_ascii_lowercase();
        x.contains("pstore") || x.contains("ramoops") || x.contains("console-ramoops")
    }).map(|l| l.trim().to_string()).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum QmpAction {
    SaveVm { tag: String },
    LoadVm { tag: String },
    Quit,
}

pub fn qmp_json(action: &QmpAction) -> String {
    match action {
        QmpAction::SaveVm { tag } => serde_json::json!({"execute":"savevm","arguments":{"tag":tag}}).to_string(),
        QmpAction::LoadVm { tag } => serde_json::json!({"execute":"loadvm","arguments":{"tag":tag}}).to_string(),
        QmpAction::Quit => serde_json::json!({"execute":"quit"}).to_string(),
    }
}

pub fn qmp_send(socket: &Path, action: &QmpAction) -> Result<String> {
    let mut stream = UnixStream::connect(socket).with_context(|| format!("connecting QMP socket {}", socket.display()))?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    let greeting = serde_json::json!({"execute":"qmp_capabilities"}).to_string();
    stream.write_all(format!("{}\n{}\n", greeting, qmp_json(action)).as_bytes())?;
    let mut buf = String::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = stream.read(&mut chunk).unwrap_or(0);
        if n == 0 { break; }
        buf.push_str(&String::from_utf8_lossy(&chunk[..n]));
        if buf.contains("\"return\"") || buf.contains("\"error\"") { break; }
    }
    Ok(buf)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotPlan {
    pub tag: String,
    pub qmp_actions: Vec<String>,
    pub overlay_rewind: String,
    pub estimated_seconds: u64,
    pub fidelity: String,
    pub provenance: String,
}

pub fn snapshot_plan(tag: &str, action: &QmpAction, rewind_seconds: u64) -> SnapshotPlan {
    SnapshotPlan {
        tag: tag.to_string(),
        qmp_actions: vec![serde_json::json!({"execute":"qmp_capabilities"}).to_string(), qmp_json(action)],
        overlay_rewind: "DERIVED: restore the copy-on-write overlay image from the named snapshot; no full disk copy".into(),
        estimated_seconds: rewind_seconds,
        fidelity: FID_STUB.into(),
        provenance: PROV_DERIVED.into(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootRequest {
    pub generation: String,
    /// QEMU machine model. `selene` requires the patched QEMU tree in
    /// `qemu/patches`; `virt` remains an explicit SPEC fallback.
    pub machine: String,
    pub mode: BootMode,
    pub kernel_only: bool,
    pub no_kvm: bool,
    /// `None` is `auto`; explicit native accelerators fail cleanly when the
    /// host or the installed QEMU binary cannot provide them.
    pub accel: Option<RequestedAccel>,
    pub headless: bool,
    pub virtio_gpu: bool,
    pub gdb: bool,
    pub trace: Option<String>,
    pub selinux: SelinuxMode,
    pub bootimg: PathBuf,
    /// Optional raw `boot.img` bytes read directly from a flashed virtual
    /// disk partition (`boot_a` / `boot_b`), bypassing host-file fallback.
    pub bootimg_bytes: Option<Vec<u8>>,
    pub bootimg_source: Option<String>,
    pub explicit_dtb: Option<PathBuf>,
    pub slot_suffix: String,
    pub out_dir: PathBuf,
    pub disk: PathBuf,
    pub profile_generation_files: Vec<String>,
    pub missing_generation_files: Vec<String>,
    pub storage_shim: PathBuf,
    pub service_overrides: PathBuf,
    pub cpu: String,
    pub cpu_reason: String,
    pub adb_host_port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchPlan {
    pub status: String,
    pub generation: String,
    pub argv: Vec<String>,
    pub config: QemuConfig,
    pub boot_stages: Vec<BootStage>,
    pub missing_tools: Vec<String>,
    pub missing_files: Vec<String>,
    pub report: BootReport,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QemuRunResult {
    pub executed: bool,
    pub timed_out: bool,
    pub exit_code: Option<i32>,
    pub serial_bytes: usize,
    pub report: BootReport,
}

pub fn plan_boot(req: &BootRequest) -> Result<LaunchPlan> {
    let missing_tools = missing_host_tools();
    let mut missing_files: Vec<String> = req.missing_generation_files.iter()
        .filter(|f| !is_host_tool(f.as_str()))
        .cloned()
        .collect();
    let has_boot_payload = req.bootimg_bytes.is_some() || req.bootimg.is_file();
    if !has_boot_payload {
        missing_files.push(format!("boot.img ({})", req.bootimg.display()));
    }
    if !req.disk.is_file() {
        missing_files.push(format!("virtual GPT disk ({})", req.disk.display()));
    }
    let requested = req.accel.unwrap_or(RequestedAccel::Auto);
    let (mut accel, mut accel_reason) = accel_for(
        std::env::consts::OS,
        std::env::consts::ARCH,
        req.accel,
        req.no_kvm,
    )?;
    let available = qemu_accelerators();
    if accel != HostAccel::Tcg
        && !available.is_empty()
        && !available.iter().any(|a| a.eq_ignore_ascii_case(accel.as_str()))
    {
        match requested {
            RequestedAccel::Kvm | RequestedAccel::Hvf => bail!(
                "--accel {} was requested but the installed qemu-system-aarch64 does not provide it (available: {})",
                requested.as_str(),
                if available.is_empty() { "none/unknown".into() } else { available.join(", ") }
            ),
            _ => {
                accel_reason = format!(
                    "{}; installed qemu-system-aarch64 does not list {} ([{}]), using MTTCG instead",
                    accel_reason,
                    accel.as_str(),
                    available.join(", ")
                );
                accel = HostAccel::Tcg;
            }
        }
    }

    let payload_dir = req.out_dir.join("payloads");
    let shim_path = req.out_dir.join("initramfs-shim.cpio");
    let boot_initrd_path = req.out_dir.join("boot-initrd.cpio.gz");
    let mut notes = vec![
        format!("Fidelity ladder: payload bytes EXACT; QEMU -M {} machine is an experimental MT6768 STUB (GIC/timer/PSCI/UART/SSPM/SiP SMC only); initramfs overlay non-destructive; virtio-gpu remains SPEC/UNSUPPORTED for real selene display", req.machine),
        format!("Accelerator: {} ({})", accel.as_str(), accel_reason),
        format!(
            "Installed qemu-system-aarch64 -accel help: [{}]",
            if available.is_empty() { "query unavailable".into() } else { available.join(", ") }
        ),
        "serial.log path is passed to QEMU; live tail and pstore/ramoops extraction are from that log".into(),
        "virtio-net user-mode networking forwards the ADB port; if adbd never starts the boot report says ADB_UNREACHABLE".into(),
    ];
    if req.virtio_gpu {
        notes.push("virtio-gpu-pci explicitly requested; this is a SPEC framebuffer stand-in, not the real MediaTek display pipeline".into());
    }
    let payloads = if let Some(bytes) = &req.bootimg_bytes {
        let src = req.bootimg_source.as_deref().unwrap_or("virtual-disk:boot");
        notes.push(format!("Bootloader stage read {} ({} bytes) directly from virtual disk", src, bytes.len()));
        Some(extract_boot_payloads_bytes(bytes, Path::new(src), &req.generation, &payload_dir)?)
    } else if req.bootimg.is_file() {
        Some(extract_boot_payloads(&req.bootimg, &req.generation, &payload_dir)?)
    } else {
        None
    };

    let shim = load_storage_shim(&req.storage_shim).unwrap_or_default();
    let services = load_service_overrides(&req.service_overrides, &req.generation).unwrap_or_default();
    let shim_files = initramfs_shim_files(&shim, &services, &req.generation);
    let _ = write_cpio_newc(&shim_files, &shim_path)?;
    notes.push(format!("STUB initramfs shim written to {} ({} entries)", shim_path.display(), shim_files.len()));

    let overlay_files = initramfs_overlay_files(&shim, &services, &req.generation);
    let (resolved_initrd, merged_with_stock) = build_boot_initrd(
        payloads.as_ref().map(|p| p.initrd.as_path()),
        &overlay_files,
        &boot_initrd_path,
    )?;
    if merged_with_stock {
        notes.push(format!(
            "Merged flashed ramdisk + non-destructive virtio-blk overlay into {} (stock /init preserved)",
            resolved_initrd.display()
        ));
    }

    let suffix = if req.slot_suffix.is_empty() { "_a" } else { req.slot_suffix.as_str() };
    let config = QemuConfig {
        generation: req.generation.clone(),
        machine: req.machine.clone(),
        cpu: req.cpu.clone(),
        cpu_reason: req.cpu_reason.clone(),
        kernel: payloads.as_ref().map(|p| p.kernel.clone()).unwrap_or_else(|| PathBuf::from("TODO(verify)")),
        initrd: if payloads.is_some() { resolved_initrd } else { PathBuf::from("TODO(verify)") },
        dtb: req.explicit_dtb.clone(),
        disk: req.disk.clone(),
        append: format!(
            "console=ttyAMA0 earlycon=pl011,0x9000000 androidboot.slot_suffix={} {}",
            suffix,
            payloads.as_ref().map(|p| p.cmdline_text.clone()).unwrap_or_default()
        ),
        serial_log: req.out_dir.join("serial.log"),
        qmp_socket: req.out_dir.join("qmp.sock"),
        adb_host_port: req.adb_host_port,
        headless: req.headless,
        no_kvm: req.no_kvm,
        accel,
        accel_reason,
        virtio_gpu: req.virtio_gpu,
        gdb: req.gdb,
        trace: req.trace.clone(),
        selinux: req.selinux,
        fidelity: FID_STUB.into(),
        provenance: format!("FIRMWARE:{} + DERIVED(QEMU -M {})", req.generation, req.machine),
        ..Default::default()
    };
    if let Some(p) = &payloads {
        if p.kernel_decompressed {
            notes.push(format!("Decompressed gzipped kernel payload to {} for QEMU -kernel", p.kernel.display()));
        }
        if let Some(dtb_path) = &p.dtb {
            let decompile = decompile_dtb(dtb_path, &req.generation, &req.out_dir.join("qemu.dts"))?;
            notes.push(format!("DTB decompile {}: {} ({})", decompile.status, decompile.reason, decompile.fidelity));
        }
        if config.dtb.is_none() {
            notes.push(format!("Using QEMU -M {} auto-generated DTB (raw SoC DTB is not passed unless --dtb is set)", req.machine));
        }
    }
    let machines = qemu_machines();
    if machines.is_empty() {
        notes.push(format!("SKIP candidate: qemu-system-aarch64 -M help could not be queried; -M {} requires the patched QEMU tree in qemu/patches", req.machine));
    } else if !machines.iter().any(|m| m.eq_ignore_ascii_case(&req.machine)) {
        notes.push(format!("SKIP: installed qemu-system-aarch64 does not list -M {} (available: {}); build the patched QEMU from qemu/patches before launching", req.machine, machines.join(", ")));
        missing_files.push(format!("patched qemu-system-aarch64 with -M {} (qemu/patches/0001-selene-machine-model.patch)", req.machine));
    }
    let report = if !missing_tools.is_empty() || !missing_files.is_empty() {
        BootReport::skip(&req.generation, missing_tools.clone(), missing_files.clone())
    } else {
        BootReport::from_log(&req.generation, "")
    };
    let status = if !missing_tools.is_empty() || !missing_files.is_empty() { "SKIP" } else { "READY" };
    Ok(LaunchPlan {
        status: status.into(),
        generation: req.generation.clone(),
        argv: if status == "READY" { config.argv() } else { vec![] },
        config: config.clone(),
        boot_stages: boot_stages(req.mode, req.kernel_only),
        missing_tools,
        missing_files,
        report,
        notes,
    })
}

/// Spawn `qemu-system-aarch64` from a READY `LaunchPlan`, enforce a bounded
/// timeout, and classify the resulting `serial.log`.
pub fn run_qemu(plan: &LaunchPlan, timeout_secs: u64) -> Result<QemuRunResult> {
    if plan.status != "READY" || plan.argv.is_empty() {
        bail!("cannot launch QEMU: launch plan status is {} ({})", plan.status, plan.report.failure_detail);
    }
    if let Some(parent) = plan.config.serial_log.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Some(parent) = plan.config.qmp_socket.parent() {
        fs::create_dir_all(parent)?;
    }
    let _ = fs::remove_file(&plan.config.serial_log);
    let _ = fs::remove_file(&plan.config.qmp_socket);

    let mut child = std::process::Command::new(&plan.argv[0])
        .args(&plan.argv[1..])
        .spawn()
        .with_context(|| format!("spawning {}", plan.argv[0]))?;

    let start = std::time::Instant::now();
    let limit = Duration::from_secs(timeout_secs.max(1));
    let mut timed_out = false;
    let exit_code = loop {
        if let Some(status) = child.try_wait()? {
            break status.code();
        }
        if start.elapsed() >= limit {
            timed_out = true;
            let _ = child.kill();
            let status = child.wait()?;
            break status.code();
        }
        std::thread::sleep(Duration::from_millis(100));
    };

    let serial = fs::read_to_string(&plan.config.serial_log).unwrap_or_default();
    let serial_bytes = serial.len();
    let mut report = BootReport::from_log(&plan.generation, &serial);
    if timed_out {
        report.notes.push(format!("QEMU run reached --timeout-secs {} and was terminated cleanly", timeout_secs));
    }
    Ok(QemuRunResult {
        executed: true,
        timed_out,
        exit_code,
        serial_bytes,
        report,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;

    #[test]
    fn status_is_explicitly_unsupported() {
        let s = status();
        assert_eq!(s.fidelity, "UNSUPPORTED");
        assert_eq!(s.phase, 3);
        assert!(s.note.contains("TODO(verify)"));
    }

    #[test]
    fn argv_uses_selene_mtk_uart_virtio_and_headless_defaults() {
        let c = QemuConfig::default();
        let argv = c.argv().join(" ");
        assert!(argv.contains("-M selene"));
        assert!(argv.contains("-cpu cortex-a76"));
        assert!(argv.contains("-kernel"));
        assert!(argv.contains("-initrd"));
        assert!(!argv.contains("-dtb"), "default selene machine should auto-generate DTB unless explicit");
        assert!(argv.contains("-append"));
        assert!(argv.contains("console=ttyS0,921600n1"));
        assert!(argv.contains("earlycon=uart8250,mmio32,0x11002000"));
        assert!(argv.contains("-netdev user,id=net0,hostfwd=tcp::5555-:5555"));
        assert!(argv.contains("virtio-net-device"));
        assert!(argv.contains("-display none"));
        assert!(!argv.contains("virtio-gpu-pci"));
        assert!(argv.contains("-accel tcg,thread=multi"), "default argv must use MTTCG: {}", argv);

        let mut with_dtb = QemuConfig::default();
        with_dtb.dtb = Some(PathBuf::from("/tmp/custom-virt.dtb"));
        assert!(with_dtb.argv().join(" ").contains("-dtb /tmp/custom-virt.dtb"));
    }

    #[test]
    fn accelerator_selection_is_data_driven_and_never_fakes_native() {
        assert_eq!(accel_for("linux", "aarch64", Some(RequestedAccel::Kvm), false).unwrap().0, HostAccel::Kvm);
        assert_eq!(accel_for("macos", "aarch64", Some(RequestedAccel::Hvf), false).unwrap().0, HostAccel::Hvf);
        assert!(accel_for("macos", "x86_64", Some(RequestedAccel::Hvf), false).is_err());
        assert!(accel_for("linux", "aarch64", Some(RequestedAccel::Kvm), true).is_err());
        let (tcg, reason) = accel_for("macos", "x86_64", None, false).unwrap();
        assert_eq!(tcg, HostAccel::Tcg);
        assert!(reason.contains("not hardware acceleration"));

        let mut c = QemuConfig::default();
        c.accel = HostAccel::Hvf;
        assert!(c.argv().join(" ").contains("-accel hvf"));
        c.accel = HostAccel::Kvm;
        assert!(c.argv().join(" ").contains("-accel kvm"));
        assert_eq!(HostAccel::Tcg.qemu_arg(), "tcg,thread=multi");
    }

    #[test]
    fn selinux_switch_is_data_driven() {
        let mut c = QemuConfig::default();
        c.selinux = SelinuxMode::Enforcing;
        assert!(c.full_append().contains("androidboot.selinux=enforcing"));
        c.selinux = SelinuxMode::Permissive;
        assert!(c.full_append().contains("androidboot.selinux=permissive"));
    }

    #[test]
    fn boot_modes_and_kernel_only_stages() {
        assert_eq!(BootMode::parse("recovery").unwrap(), BootMode::Recovery);
        assert!(BootMode::parse("nonsense").is_err());
        assert_eq!(boot_stages(BootMode::Android, true), vec![BootStage::DirectKernel]);
        assert!(boot_stages(BootMode::Android, false).contains(&BootStage::MinimalBootloader));
    }

    #[test]
    fn failure_classification_and_avc_grouping() {
        let log = "\
[    0.000000] Linux version 5.10\n\
init: init first stage started!\n\
init: Service vendor.foo crashed\n\
init: Service vendor.foo crashed\n\
init: Service vendor.foo crashed\n\
avc: denied { read } scontext=u:r:init:s0 tcontext=u:object_r:vendor_file:s0\n\
";
        let (class, _) = classify_log(log);
        assert_eq!(class, FailureClass::InitCrashLoop);
        let groups = group_avc_denials(log);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].source, "u:r:init:s0");
        assert_eq!(groups[0].target, "u:object_r:vendor_file:s0");
        let panic = classify_log("Kernel panic - not syncing\n");
        assert_eq!(panic.0, FailureClass::KernelPanic);
        let avb = classify_log("AVB: vbmeta verification failed\n");
        assert_eq!(avb.0, FailureClass::AvbFailure);
        let missing = classify_log("init: failed to mount /dev/block/by-name/vendor\n");
        assert_eq!(missing.0, FailureClass::MissingPartition);
        let adb = classify_log("init: sys.boot_completed=1\n");
        assert_eq!(adb.0, FailureClass::AdbUnreachable);
    }

    #[test]
    fn skip_report_never_claims_pass() {
        let r = BootReport::skip("s", vec!["qemu-system-aarch64".into()], vec!["system.img".into()]);
        assert_eq!(r.status, "SKIP");
        assert_eq!(r.failure_class, FailureClass::Skip);
        assert!(r.text().contains("SKIP is not PASS"));
        assert!(r.timeline.iter().all(|e| !e.reached));
    }

    #[test]
    fn cpio_newc_has_header_and_trailer() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("shim.cpio");
        let mut files = BTreeMap::new();
        files.insert("init".to_string(), b"#!/bin/sh\n".to_vec());
        assert_eq!(write_cpio_newc(&files, &out).unwrap(), 1);
        let data = fs::read(&out).unwrap();
        assert!(data.starts_with(b"070701"));
        assert!(String::from_utf8_lossy(&data).contains("TRAILER!!!"));
    }

    #[test]
    fn qmp_snapshot_plan_has_save_load_and_seconds() {
        let p = snapshot_plan("before-fail", &QmpAction::SaveVm { tag: "before-fail".into() }, 2);
        assert!(p.qmp_actions.iter().any(|a| a.contains("savevm")));
        assert_eq!(p.estimated_seconds, 2);
        assert_eq!(p.fidelity, FID_STUB);
        assert!(qmp_json(&QmpAction::LoadVm { tag: "before-fail".into() }).contains("loadvm"));
    }

    #[test]
    fn service_overrides_are_filtered_by_data_not_code() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("services.toml");
        fs::write(&p, "version = 1\n[[service]]\ngeneration = \"s\"\nname = \"a\"\naction = \"disable\"\n[[service]]\ngeneration = \"t\"\nname = \"b\"\naction = \"stub\"\n").unwrap();
        let s = load_service_overrides(&p, "s").unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].name, "a");
        let t = load_service_overrides(&p, "t").unwrap();
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].name, "b");
        assert!(initrc_override(&t, "t").contains("selene_stub_b"));
    }

    #[test]
    fn new_generation_needs_no_code_change() {
        // A manifest with a third key is loaded into generic structs; no key
        // appears in a match branch in this crate.
        let gen = "t";
        let shim = StorageShimConfig::default();
        let services = vec![ServiceOverride { generation: gen.into(), name: "vendor.future".into(), action: "disable".into(), reason: "future".into() }];
        let rc = initrc_override(&services, gen);
        assert!(rc.contains("vendor.future"));
        assert!(storage_shim_script(&shim, gen).contains("Generation: t"));
    }

    #[test]
    fn pstore_extraction_finds_ramoops() {
        let lines = pstore_ramoops_lines("pstore: console-ramoops-0\nrandom line\n");
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("ramoops"));
    }

    #[test]
    fn boot_initrd_merges_non_destructive_overlay_with_stock_ramdisk() {
        let dir = tempfile::tempdir().unwrap();
        let stock = dir.path().join("stock.cpio");
        let mut stock_files = BTreeMap::new();
        stock_files.insert("init".to_string(), b"STOCK-FIRST-STAGE-INIT".to_vec());
        write_cpio_newc(&stock_files, &stock).unwrap();

        let shim = StorageShimConfig::default();
        let overlay = initramfs_overlay_files(&shim, &[], "s");
        assert!(!overlay.contains_key("init"), "overlay must never overwrite flashed /init");
        assert!(overlay.contains_key("selene-storage.sh"));

        let out = dir.path().join("boot-initrd.cpio.gz");
        let (_, merged) = build_boot_initrd(Some(&stock), &overlay, &out).unwrap();
        assert!(merged);
        let bytes = fs::read(&out).unwrap();
        assert!(bytes.windows(b"STOCK-FIRST-STAGE-INIT".len()).any(|w| w == b"STOCK-FIRST-STAGE-INIT"));
        assert!(bytes.windows(b"selene-storage.sh".len()).any(|w| w == b"selene-storage.sh"));
    }

    #[test]
    fn gzip_kernel_with_bootimg_padding_is_decompressed() {
        if tool_path("gzip").is_none() { return; }
        let dir = tempfile::tempdir().unwrap();
        let gz_path = dir.path().join("kernel.gz");
        let img_path = dir.path().join("kernel.img");
        let mut raw = vec![0u8; 128];
        raw[56..60].copy_from_slice(b"ARMd");

        let mut child = ProcessCommand::new("gzip")
            .arg("-c")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(&raw).unwrap();
        let compressed = child.wait_with_output().unwrap();
        assert!(compressed.status.success());
        let mut gz = compressed.stdout;
        gz.extend_from_slice(&[0, 0, 0, 0]);
        fs::write(&gz_path, &gz).unwrap();

        assert!(try_gunzip_kernel(&gz_path, &img_path));
        assert_eq!(fs::read(&img_path).unwrap(), raw);
    }

    #[test]
    fn run_qemu_rejects_skip_launch_plan() {
        let plan = LaunchPlan {
            status: "SKIP".into(),
            generation: "s".into(),
            argv: vec![],
            config: QemuConfig::default(),
            boot_stages: vec![BootStage::DirectKernel],
            missing_tools: vec!["qemu-system-aarch64".into()],
            missing_files: vec![],
            report: BootReport::skip("s", vec!["qemu-system-aarch64".into()], vec![]),
            notes: vec![],
        };
        assert!(run_qemu(&plan, 1).is_err());
    }
}
