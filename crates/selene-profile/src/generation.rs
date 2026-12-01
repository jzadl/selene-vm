//! Open-ended vendor-generation axis.
//!
//! Generation-specific behavior lives in TOML overlays and a manifest, never
//! in Rust `if` branches keyed by `r`/`s`/`t`. Detection reads the real
//! boot.img through `scripts/firmware_inspect.py` (AOSP bootimg.h layout) and
//! compares only fields declared by each overlay's `[detection]` table.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub const PROV_FIRMWARE: &str = "FIRMWARE";
pub const FIDELITY_EXACT: &str = "EXACT";
pub const FIDELITY_STUB: &str = "STUB";
pub const FIDELITY_UNSUPPORTED: &str = "UNSUPPORTED";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GenerationAxis {
    pub manifest: String,
    pub keys: Vec<String>,
    pub selected: String,
    pub detection: String,
    pub provenance: String,
    pub fidelity: String,
}

impl Default for GenerationAxis {
    fn default() -> Self {
        GenerationAxis {
            manifest: "profiles/selene/generations.toml".into(),
            keys: vec![],
            selected: String::new(),
            detection: "TODO(verify)".into(),
            provenance: "TODO(verify)".into(),
            fidelity: FIDELITY_UNSUPPORTED.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GenerationManifest {
    pub version: u32,
    pub root: String,
    pub base_profile: String,
    pub firmware_manifest: String,
    pub description: String,
    pub generation: Vec<GenerationEntry>,
}

impl Default for GenerationManifest {
    fn default() -> Self {
        GenerationManifest {
            version: 1,
            root: ".".into(),
            base_profile: "selene.toml".into(),
            firmware_manifest: "firmware/MANIFEST.toml".into(),
            description: String::new(),
            generation: vec![],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GenerationEntry {
    pub key: String,
    pub label: String,
    pub vendor_era: String,
    pub overlay: String,
    pub patches: Vec<String>,
    pub firmware: String,
    pub firmware_asset: String,
    pub status: String,
    pub required_files: Vec<String>,
    pub present_files: Vec<String>,
}

impl Default for GenerationEntry {
    fn default() -> Self {
        GenerationEntry {
            key: String::new(),
            label: String::new(),
            vendor_era: String::new(),
            overlay: String::new(),
            patches: vec![],
            firmware: String::new(),
            firmware_asset: String::new(),
            status: "SKIP".into(),
            required_files: vec![],
            present_files: vec![],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedGeneration {
    pub key: String,
    pub label: String,
    pub explicit: bool,
    pub detection: JsonValue,
    pub entry: GenerationEntry,
}

#[derive(Debug, Clone)]
pub struct GenerationSet {
    pub manifest_path: PathBuf,
    pub root: PathBuf,
    pub manifest: GenerationManifest,
    pub overlays: BTreeMap<String, toml::Value>,
}

fn json_string(v: &JsonValue, path: &[&str]) -> Option<String> {
    let mut cur = v;
    for p in path {
        cur = cur.get(*p)?;
    }
    match cur {
        JsonValue::String(s) => Some(s.clone()),
        JsonValue::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn detection_field(facts: &JsonValue, key: &str) -> Option<String> {
    match key {
        "os_version_major" => json_string(facts, &["os_version", "major"]),
        "os_version_minor" => json_string(facts, &["os_version", "minor"]),
        "os_version_patch" => json_string(facts, &["os_version", "patch"]),
        "android_version" => json_string(facts, &["os_version", "android_version"]),
        "os_patch_level" => json_string(facts, &["os_version", "os_patch_level"]),
        "miui_version" => json_string(facts, &["miui_version"]),
        "build_fingerprint" | "build_fingerprint_contains" => json_string(facts, &["build_fingerprint"]),
        "cmdline" | "cmdline_contains" => json_string(facts, &["cmdline"]),
        "header_version" => json_string(facts, &["header_version"]),
        other => json_string(facts, &[other]),
    }
}

fn toml_string(v: &toml::Value) -> Option<String> {
    match v {
        toml::Value::String(s) => Some(s.clone()),
        toml::Value::Integer(i) => Some(i.to_string()),
        toml::Value::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

impl GenerationSet {
    pub fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path)
            .with_context(|| format!("reading generation manifest {}", path.display()))?;
        let manifest: GenerationManifest = toml::from_str(&text)
            .with_context(|| format!("parsing generation manifest {}", path.display()))?;
        let base = path.parent().unwrap_or_else(|| Path::new("."));
        let root = if Path::new(&manifest.root).is_absolute() {
            PathBuf::from(&manifest.root)
        } else {
            base.join(&manifest.root)
        };
        let root = root.canonicalize().unwrap_or(root);
        let mut overlays = BTreeMap::new();
        for e in &manifest.generation {
            let p = root.join(&e.overlay);
            let text = fs::read_to_string(&p)
                .with_context(|| format!("reading generation overlay {} for key {}", p.display(), e.key))?;
            let v: toml::Value = toml::from_str(&text)
                .with_context(|| format!("parsing generation overlay {}", p.display()))?;
            overlays.insert(e.key.clone(), v);
        }
        Ok(GenerationSet { manifest_path: path.to_path_buf(), root, manifest, overlays })
    }

    pub fn path(&self, p: &str) -> PathBuf {
        let q = Path::new(p);
        if q.is_absolute() { q.to_path_buf() } else { self.root.join(q) }
    }

    pub fn keys(&self) -> Vec<String> {
        self.manifest.generation.iter().map(|e| e.key.clone()).collect()
    }

    pub fn entry(&self, key: &str) -> Result<&GenerationEntry> {
        self.manifest.generation.iter().find(|e| e.key == key)
            .with_context(|| format!("generation {:?} is not in {}", key, self.manifest_path.display()))
    }

    pub fn default_bootimg(&self) -> Result<PathBuf> {
        let e = self.manifest.generation.iter().find(|e| e.status == "REAL")
            .with_context(|| "no REAL generation in manifest; supply --bootimg or --generation")?;
        Ok(self.path(&e.firmware))
    }

    fn probe_facts(&self, bootimg: &Path) -> Result<JsonValue> {
        let script = self.path("scripts/firmware_inspect.py");
        if !script.is_file() {
            bail!("TODO(verify): firmware inspector {} is missing", script.display());
        }
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let stem = format!("selene-firmware-{}-{}-{}", std::process::id(), nanos, bootimg.file_name().unwrap_or_default().to_string_lossy().replace('.', "_"));
        let out_dir = std::env::temp_dir().join(format!("{stem}-out"));
        let json = std::env::temp_dir().join(format!("{stem}.json"));
        let out = Command::new("python3")
            .arg(&script)
            .arg("--boot").arg(bootimg)
            .arg("--generation").arg("probe")
            .arg("--out-dir").arg(&out_dir)
            .arg("--json").arg(&json)
            .output()
            .with_context(|| format!("running firmware inspector on {}", bootimg.display()))?;
        if !out.status.success() {
            bail!("firmware inspector failed for {}: {}", bootimg.display(), String::from_utf8_lossy(&out.stderr));
        }
        let text = fs::read_to_string(&json)
            .with_context(|| format!("reading firmware facts {}", json.display()))?;
        let facts: JsonValue = serde_json::from_str(&text).context("parsing firmware facts JSON")?;
        let _ = fs::remove_dir_all(&out_dir);
        let _ = fs::remove_file(&json);
        Ok(facts)
    }

    pub fn detect_key(&self, facts: &JsonValue) -> Result<String> {
        let mut candidates = Vec::new();
        for e in &self.manifest.generation {
            let overlay = self.overlays.get(&e.key)
                .with_context(|| format!("missing overlay for generation {}", e.key))?;
            let det = match overlay.get("detection").and_then(|v| v.as_table()) {
                Some(t) => t,
                None => continue,
            };
            let mut total = 0usize;
            let mut matched = 0usize;
            for (k, v) in det {
                total += 1;
                let expected = match toml_string(v) { Some(x) => x, None => continue };
                let actual = detection_field(facts, k).unwrap_or_default();
                let ok = match k.as_str() {
                    "build_fingerprint_contains" => actual.contains(&expected),
                    "cmdline_contains" => actual.contains(&expected),
                    _ => actual == expected,
                };
                if ok { matched += 1; }
            }
            if total > 0 && matched == total {
                candidates.push(e.key.clone());
            }
        }
        if candidates.is_empty() {
            bail!("boot.img detection matched no generation overlay. Supply --generation explicitly; no closest match was chosen.");
        }
        if candidates.len() > 1 {
            bail!("ambiguous boot.img detection: overlays {} all match. Supply --generation explicitly.", candidates.join(", "));
        }
        Ok(candidates.remove(0))
    }

    pub fn detect(&self, bootimg: &Path) -> Result<(String, JsonValue)> {
        let facts = self.probe_facts(bootimg)?;
        let key = self.detect_key(&facts)?;
        Ok((key, facts))
    }

    pub fn resolve(&self, explicit: Option<&str>, bootimg: Option<&Path>) -> Result<ResolvedGeneration> {
        if let Some(key) = explicit {
            let entry = self.entry(key)?.clone();
            return Ok(ResolvedGeneration {
                key: key.to_string(),
                label: entry.label.clone(),
                explicit: true,
                detection: serde_json::json!({"source": "explicit --generation"}),
                entry,
            });
        }
        let path = match bootimg {
            Some(p) => p.to_path_buf(),
            None => self.default_bootimg()?,
        };
        if !path.is_file() {
            bail!("TODO(verify): boot.img {} is missing; supply --generation or --bootimg", path.display());
        }
        let (key, facts) = self.detect(&path)?;
        let entry = self.entry(&key)?.clone();
        Ok(ResolvedGeneration {
            key,
            label: entry.label.clone(),
            explicit: false,
            detection: facts,
            entry,
        })
    }

    pub fn missing_files(&self, key: &str) -> Vec<String> {
        let e = match self.entry(key) { Ok(e) => e, Err(_) => return vec![] };
        e.required_files.iter()
            .filter(|f| !e.present_files.iter().any(|p| p == *f))
            .cloned()
            .collect()
    }

    fn merge_value(dst: &mut toml::Value, src: &toml::Value) {
        match (dst, src) {
            (toml::Value::Table(a), toml::Value::Table(b)) => {
                for (k, v) in b {
                    if let Some(existing) = a.get_mut(k) {
                        Self::merge_value(existing, v);
                    } else {
                        a.insert(k.clone(), v.clone());
                    }
                }
            }
            (d, s) => *d = s.clone(),
        }
    }

    pub fn merged_profile_text(&self, key: &str) -> Result<String> {
        let base_path = self.path(&self.manifest.base_profile);
        let base_text = fs::read_to_string(&base_path)
            .with_context(|| format!("reading base profile {}", base_path.display()))?;
        let mut base: toml::Value = toml::from_str(&base_text)
            .with_context(|| format!("parsing base profile {}", base_path.display()))?;
        let entry = self.entry(key)?;
        let overlay = self.overlays.get(key)
            .with_context(|| format!("missing overlay for generation {}", key))?;
        if let Some(patch) = overlay.get("profile_patch") {
            Self::merge_value(&mut base, patch);
        }
        for p in &entry.patches {
            let path = self.path(p);
            let text = fs::read_to_string(&path)
                .with_context(|| format!("reading generation patch {}", path.display()))?;
            let patch: toml::Value = toml::from_str(&text)
                .with_context(|| format!("parsing generation patch {}", path.display()))?;
            Self::merge_value(&mut base, &patch);
        }
        if let Some(table) = base.as_table_mut() {
            let mut axis = toml::map::Map::new();
            axis.insert("manifest".into(), toml::Value::String(self.manifest_path.display().to_string()));
            axis.insert("keys".into(), toml::Value::Array(self.keys().into_iter().map(toml::Value::String).collect()));
            axis.insert("selected".into(), toml::Value::String(key.to_string()));
            axis.insert("provenance".into(), toml::Value::String(format!("{PROV_FIRMWARE}:{key}")));
            axis.insert("fidelity".into(), toml::Value::String(FIDELITY_EXACT.into()));
            table.insert("vendor_generation".into(), toml::Value::Table(axis));
        }
        toml::to_string_pretty(&base).context("serializing merged generation profile")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_manifest(root: &Path, keys: &[&str]) -> PathBuf {
        let profiles = root.join("profiles");
        fs::create_dir_all(&profiles).unwrap();
        let mut lines = vec![
            "version = 1".to_string(),
            format!("root = {}", toml::Value::String(root.display().to_string())),
            "base_profile = \"base.toml\"".to_string(),
            "firmware_manifest = \"firmware.toml\"".to_string(),
        ];
        fs::write(root.join("base.toml"), "[meta]\nnotes = \"base\"\n").unwrap();
        for k in keys {
            fs::write(profiles.join(format!("gen-{k}.toml")), format!(
                "key = \"{k}\"\n[detection]\nandroid_version = \"9.0.0\"\n[profile_patch.meta]\nnotes = \"{k}\"\n"
            )).unwrap();
            lines.push("[[generation]]".into());
            lines.push(format!("key = \"{k}\""));
            lines.push(format!("label = \"{k}\""));
            lines.push(format!("overlay = \"profiles/gen-{k}.toml\""));
            lines.push("patches = []".into());
            lines.push(format!("firmware = \"fw-{k}.img\""));
            lines.push("status = \"SKIP\"".into());
        }
        let p = profiles.join("generations.toml");
        fs::write(&p, lines.join("\n") + "\n").unwrap();
        p
    }

    #[test]
    fn open_ended_manifest_loads_a_third_key_without_code_changes() {
        let dir = tempfile::tempdir().unwrap();
        let p = temp_manifest(dir.path(), &["r", "s", "t"]);
        let set = GenerationSet::load(&p).unwrap();
        assert_eq!(set.keys(), vec!["r", "s", "t"]);
        let merged = set.merged_profile_text("t").unwrap();
        assert!(merged.contains("notes = \"t\""));
        assert!(merged.contains("selected = \"t\""));
    }

    #[test]
    fn exact_detection_rejects_ambiguity() {
        let dir = tempfile::tempdir().unwrap();
        let p = temp_manifest(dir.path(), &["x", "y"]);
        let set = GenerationSet::load(&p).unwrap();
        let facts = serde_json::json!({"os_version": {"android_version": "9.0.0"}});
        let err = set.detect_key(&facts).unwrap_err();
        assert!(format!("{}", err).contains("ambiguous"));
    }

    #[test]
    fn detection_does_not_pick_a_closest_match() {
        let dir = tempfile::tempdir().unwrap();
        let p = temp_manifest(dir.path(), &["x"]);
        let set = GenerationSet::load(&p).unwrap();
        let facts = serde_json::json!({"os_version": {"android_version": "8.0.0"}});
        let err = set.detect_key(&facts).unwrap_err();
        assert!(format!("{}", err).contains("no generation overlay"));
        assert!(format!("{}", err).contains("no closest match"));
    }

    #[test]
    fn detection_matches_all_os_version_cmdline_and_miui_fields() {
        let dir = tempfile::tempdir().unwrap();
        let profiles = dir.path().join("profiles");
        fs::create_dir_all(&profiles).unwrap();
        fs::write(dir.path().join("base.toml"), "[meta]\nnotes = \"base\"\n").unwrap();
        fs::write(profiles.join("gen-z.toml"), r#"
[detection]
os_version_major = 12
os_version_minor = 0
os_version_patch = 0
os_patch_level = "2024-04"
android_version = "12.0.0"
miui_version = "V14.0.7.0.TKUMIXM"
build_fingerprint_contains = "V14.0.7.0.TKUMIXM"
cmdline_contains = "buildvariant=user"
header_version = 2

[profile_patch.meta]
notes = "z"
"#).unwrap();
        let manifest = profiles.join("generations.toml");
        let root_literal = format!("{:?}", dir.path());
        fs::write(&manifest, format!(r#"version = 1
root = {}
base_profile = "base.toml"
firmware_manifest = "firmware.toml"

[[generation]]
key = "z"
label = "ZVendor"
overlay = "profiles/gen-z.toml"
patches = []
firmware = "fw-z.img"
status = "REAL"
"#, root_literal)).unwrap();
        let set = GenerationSet::load(&manifest).unwrap();
        let facts = serde_json::json!({
            "os_version": {"major": 12, "minor": 0, "patch": 0, "android_version": "12.0.0", "os_patch_level": "2024-04"},
            "miui_version": "V14.0.7.0.TKUMIXM",
            "build_fingerprint": "Redmi/selene/selene:12/TP1A/V14.0.7.0.TKUMIXM:user/release-keys",
            "cmdline": "bootopt=64S3,32N2,64N2 buildvariant=user",
            "header_version": 2
        });
        assert_eq!(set.detect_key(&facts).unwrap(), "z");
    }
}
