//! `selene-qemu` — Phase 3 aarch64 QEMU `virt` launch glue.
//!
//! This crate is deliberately data-driven. Generation keys (`r`, `s`, or a
//! future `t`) are strings from TOML; Rust code never branches on those letters.
//! QEMU `virt` hardware, the storage shim, service overrides, and the initramfs
//! are labelled `STUB`/`SPEC`. Real boot.img payloads are `EXACT` bytes from
//! `FIRMWARE:<generation>`; anything the DTB header does not expose remains
//! `TODO(verify)`. Missing host tools produce `SKIP`, never a false `PASS`.

pub mod msdc;
pub mod mmio;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as FmtWrite;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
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
        note: "TODO(verify): QEMU virt substitutes are STUB/SPEC, not MediaTek hardware; missing tools SKIP",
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

    /// QEMU's `-accel` argument. TCG uses MTTCG (multi-thread TCG).
    pub fn qemu_arg(self) -> &'static str {
        match self {
            HostAccel::Kvm => "kvm",
            HostAccel::Hvf => "hvf",
            HostAccel::Tcg => "tcg,thread=multi",
        }
    }
}

/// Explicit accelerator request from `--accel`.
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

pub fn host_accel(no_kvm: bool) -> (HostAccel, String) {
    accel_for(no_kvm, None).unwrap_or_else(|_| (HostAccel::Tcg, "DERIVED: accel fallback to TCG".into()))
}

/// Resolve the accelerator. Explicit kvm/hvf fail cleanly when unavailable;
/// auto prefers native then falls back to MTTCG.
pub fn accel_for(no_kvm: bool, requested: Option<RequestedAccel>) -> Result<(HostAccel, String)> {
    let req = requested.unwrap_or(RequestedAccel::Auto);
    if no_kvm && matches!(req, RequestedAccel::Kvm | RequestedAccel::Hvf) {
        bail!("--no-kvm conflicts with --accel {}", req.as_str());
    }
    let arch = std::env::consts::ARCH;
    let os = std::env::consts::OS;
    let has_kvm = arch == "aarch64" && os == "linux";
    let has_hvf = arch == "aarch64" && os == "macos";
    match req {
        RequestedAccel::Kvm => {
            if has_kvm {
                Ok((HostAccel::Kvm, "DERIVED: KVM requested and available".into()))
            } else {
                bail!("--accel kvm requested but KVM is unavailable on {}-{}", arch, os)
            }
        }
        RequestedAccel::Hvf => {
            if has_hvf {
                Ok((HostAccel::Hvf, "DERIVED: HVF requested and available".into()))
            } else {
                bail!("--accel hvf requested but HVF is unavailable on {}-{}", arch, os)
            }
        }
        RequestedAccel::Tcg => Ok((HostAccel::Tcg, "DERIVED: TCG requested".into())),
        RequestedAccel::Auto => {
            if no_kvm {
                Ok((HostAccel::Tcg, "DERIVED: --no-kvm requested; MTTCG".into()))
            } else if has_kvm {
                Ok((HostAccel::Kvm, "DERIVED: host is aarch64 Linux; KVM".into()))
            } else if has_hvf {
                Ok((HostAccel::Hvf, "DERIVED: host is aarch64 macOS; HVF".into()))
            } else {
                Ok((HostAccel::Tcg, format!("DERIVED: host is {}-{}; MTTCG", arch, os)))
            }
        }
    }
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
    /// None for `virt` (QEMU generates its own DTB; the MediaTek DTB must
    /// never be passed to `virt`). Some for `selene` (real DTB).
    pub dtb: Option<PathBuf>,
    pub disk: PathBuf,
    pub append: String,
    pub serial_log: PathBuf,
    pub qmp_socket: PathBuf,
    pub adb_host_port: u16,
    pub adb_guest_port: u16,
    pub headless: bool,
    pub no_kvm: bool,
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
            machine: "virt".into(),
            cpu: "cortex-a76".into(),
            cpu_reason: "QEMU virt supports cortex-a76 as a big-core stand-in; the real DTB has A55 little and A75 big cores. A76 is a newer functional model, not an A75/A55 big.LITTLE reproduction; no cycle or errata fidelity is claimed.".into(),
            smp: 8,
            memory_mb: 2048,
            kernel: PathBuf::from("TODO(verify)"),
            initrd: PathBuf::from("TODO(verify)"),
            dtb: None,
            disk: PathBuf::from("TODO(verify)"),
            append: "console=ttyAMA0 earlycon=pl011,0x9000000 androidboot.slot_suffix=_a".into(),
            serial_log: PathBuf::from("serial.log"),
            qmp_socket: PathBuf::from(".selene-vm/qmp.sock"),
            adb_host_port: 5555,
            adb_guest_port: 5555,
            headless: true,
            no_kvm: false,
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
        let (accel, _reason) = host_accel(self.no_kvm);
        let mut a = vec![
            "qemu-system-aarch64".to_string(),
            "-M".into(), self.machine.clone(),
            "-cpu".into(), self.cpu.clone(),
            "-accel".into(), accel.qemu_arg().into(),
            "-smp".into(), self.smp.to_string(),
            "-m".into(), self.memory_mb.to_string(),
            "-kernel".into(), self.kernel.display().to_string(),
            "-initrd".into(), self.initrd.display().to_string(),
        ];
        // Only pass -dtb when a DTB is explicitly provided (selene machine).
        // For virt, QEMU generates its own DTB; passing the MediaTek DTB
        // would be wrong.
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
            if self.machine == "selene" {
                a.push("selene-fb".into());
            } else {
                a.push("virtio-gpu-pci".into());
            }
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
    let out = match std::process::Command::new("gzip").args(["-dc"]).arg(gz_path).output() {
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
            notes: vec!["QEMU virt hardware and init services are STUB/SPEC; only payload bytes are EXACT firmware".into()],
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
    pub mode: BootMode,
    pub kernel_only: bool,
    pub no_kvm: bool,
    pub headless: bool,
    pub gdb: bool,
    pub trace: Option<String>,
    pub selinux: SelinuxMode,
    pub bootimg: PathBuf,
    pub out_dir: PathBuf,
    pub disk: PathBuf,
    pub profile_generation_files: Vec<String>,
    pub missing_generation_files: Vec<String>,
    pub storage_shim: PathBuf,
    pub service_overrides: PathBuf,
    pub cpu: String,
    pub cpu_reason: String,
    pub adb_host_port: u16,
    pub machine: String,
    pub accel: Option<RequestedAccel>,
    pub gpu: bool,
    pub dtb_override: Option<PathBuf>,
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

pub fn plan_boot(req: &BootRequest) -> Result<LaunchPlan> {
    let missing_tools = missing_host_tools();
    let mut missing_files: Vec<String> = req.missing_generation_files.iter()
        .filter(|f| !is_host_tool(f.as_str()))
        .cloned()
        .collect();
    if !req.bootimg.is_file() {
        missing_files.push(format!("boot.img ({})", req.bootimg.display()));
    }
    if !req.disk.is_file() {
        missing_files.push(format!("virtual GPT disk ({})", req.disk.display()));
    }
    let report = if !missing_tools.is_empty() || !missing_files.is_empty() {
        BootReport::skip(&req.generation, missing_tools.clone(), missing_files.clone())
    } else {
        BootReport::from_log(&req.generation, "")
    };
    let payload_dir = req.out_dir.join("payloads");
    let shim_path = req.out_dir.join("initramfs-shim.cpio");
    let mut notes = vec![
        "Fidelity ladder: payload bytes EXACT; QEMU virt/DT replacements FAITHFUL/SPEC; initramfs and service overrides STUB; virtio-gpu UNSUPPORTED until explicitly enabled".into(),
        "KVM is used only on aarch64 hosts; all other hosts use TCG".into(),
        "serial.log path is passed to QEMU; live tail and pstore/ramoops extraction are from that log".into(),
        "virtio-net user-mode networking forwards the ADB port; if adbd never starts the boot report says ADB_UNREACHABLE".into(),
    ];
    let payloads = if missing_tools.is_empty() && req.bootimg.is_file() {
        Some(extract_boot_payloads(&req.bootimg, &req.generation, &payload_dir)?)
    } else {
        None
    };
    let shim = load_storage_shim(&req.storage_shim).unwrap_or_default();
    let services = load_service_overrides(&req.service_overrides, &req.generation).unwrap_or_default();
    let shim_files = initramfs_shim_files(&shim, &services, &req.generation);
    let _ = write_cpio_newc(&shim_files, &shim_path)?;
    notes.push(format!("STUB initramfs shim written to {} ({} entries)", shim_path.display(), shim_files.len()));
    let mut config = QemuConfig {
        generation: req.generation.clone(),
        machine: req.machine.clone(),
        cpu: req.cpu.clone(),
        cpu_reason: req.cpu_reason.clone(),
        kernel: payloads.as_ref().map(|p| p.kernel.clone()).unwrap_or_else(|| PathBuf::from("TODO(verify)")),
        initrd: payloads.as_ref().map(|p| p.initrd.clone()).unwrap_or_else(|| PathBuf::from("TODO(verify)")),
        // virt generates its own DTB; the MediaTek DTB must never be passed
        // to virt. Only `selene` receives the real DTB.
        dtb: if req.machine == "selene" {
            req.dtb_override.clone().or_else(|| payloads.as_ref().and_then(|p| p.dtb.clone()))
        } else {
            None
        },
        disk: req.disk.clone(),
        append: format!("console=ttyAMA0 earlycon=pl011,0x9000000 androidboot.slot_suffix=_a {}", payloads.as_ref().map(|p| p.cmdline_text.clone()).unwrap_or_default()),
        serial_log: req.out_dir.join("serial.log"),
        qmp_socket: req.out_dir.join("qmp.sock"),
        adb_host_port: req.adb_host_port,
        headless: req.headless,
        no_kvm: req.no_kvm,
        gdb: req.gdb,
        trace: req.trace.clone(),
        selinux: req.selinux,
        virtio_gpu: req.gpu,
        fidelity: FID_STUB.into(),
        provenance: format!("FIRMWARE:{} + DERIVED(QEMU {})", req.generation, req.machine),
        ..Default::default()
    };
    if let Some(p) = &payloads {
        if let Some(dtb_path) = &p.dtb {
            let decompile = decompile_dtb(dtb_path, &req.generation, &req.out_dir.join("qemu.dts"))?;
            notes.push(format!("DTB decompile {}: {} ({})", decompile.status, decompile.reason, decompile.fidelity));
        }
        if p.kernel_decompressed {
            notes.push("kernel was gzip; decompressed to arm64 Image (ARMd at offset 56)".into());
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_is_explicitly_unsupported() {
        let s = status();
        assert_eq!(s.fidelity, "UNSUPPORTED");
        assert_eq!(s.phase, 3);
        assert!(s.note.contains("TODO(verify)"));
    }

    #[test]
    fn argv_uses_virt_pl011_virtio_and_headless_defaults() {
        let c = QemuConfig::default();
        let argv = c.argv().join(" ");
        assert!(argv.contains("-M virt"));
        assert!(argv.contains("-cpu cortex-a76"));
        assert!(argv.contains("-kernel"));
        assert!(argv.contains("-initrd"));
        assert!(!argv.contains("-dtb"));
        assert!(argv.contains("-append"));
        assert!(argv.contains("console=ttyAMA0"));
        assert!(argv.contains("-netdev user,id=net0,hostfwd=tcp::5555-:5555"));
        assert!(argv.contains("virtio-net-device"));
        assert!(argv.contains("-display none"));
        assert!(!argv.contains("virtio-gpu-pci"));
        if std::env::consts::ARCH == "aarch64" {
            assert!(argv.contains("-accel kvm"));
        } else {
            assert!(argv.contains("-accel tcg"));
        }
    }

    #[test]
    fn virt_does_not_pass_mediatek_dtb() {
        let c = QemuConfig::default();
        assert_eq!(c.machine, "virt");
        assert!(c.dtb.is_none());
        let argv = c.argv();
        assert!(!argv.iter().any(|a| a == "-dtb"));
        // selene machine with explicit DTB does pass it
        let mut s = QemuConfig::default();
        s.machine = "selene".into();
        s.dtb = Some(PathBuf::from("/tmp/dtb.img"));
        let argv2 = s.argv();
        assert!(argv2.iter().any(|a| a == "-dtb"));
        assert!(argv2.iter().any(|a| a == "/tmp/dtb.img"));
    }

    #[test]
    fn gunzip_kernel_checks_armd_magic() {
        // Non-gzip kernel is not decompressed
        let dir = tempfile::tempdir().unwrap();
        let gz = dir.path().join("k.gz");
        let img = dir.path().join("k.img");
        fs::write(&gz, b"not gzip").unwrap();
        assert!(!try_gunzip_kernel(&gz, &img));
        // gzip without ARMd magic is rejected
        // (gzip tool may be missing in CI; then try_gunzip returns false)
        if tool_path("gzip").is_some() {
            use std::io::Write as _;
            let mut enc = std::process::Command::new("gzip").args(["-c"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
            enc.stdin.take().unwrap().write_all(b"hello world not a kernel").unwrap();
            let out = enc.wait_with_output().unwrap();
            let gz2 = dir.path().join("k2.gz");
            fs::write(&gz2, &out.stdout).unwrap();
            assert!(!try_gunzip_kernel(&gz2, &img));
        }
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
}
