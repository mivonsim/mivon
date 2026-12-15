//! Operasi lifecycle machine di filesystem.
//!
//! Satu machine = `<root>/<name>/` berisi:
//! - `machine.toml` — konfigurasi (lihat `doc/emulator/08-configuration.md`)
//! - `state.json`   — status lifecycle
//!
//! Tidak ada state tersembunyi di luar direktori machine.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::EmuConfig;
use serde::Serialize;

use crate::state::{MachineState, MachineStatus};

/// Ringkasan machine untuk `list`/`inspect`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MachineDetails {
    #[serde(flatten)]
    pub state: MachineState,
    pub architecture: Option<String>,
    pub profile: Option<String>,
    pub ram_base: Option<u64>,
    pub ram_size: Option<u64>,
}

/// Pengelola direktori machine.
#[derive(Debug, Clone)]
pub struct Manager {
    root: PathBuf,
}

impl Manager {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn machine_dir(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// Buat machine baru. Gagal bila nama tidak valid atau sudah ada.
    ///
    /// `config` = salin file TOML yang sudah ada (tidak boleh digabung dengan
    /// `arch`/`profile`). Tanpa `config`, template minimal dibuat dari
    /// `arch`/`profile`.
    pub fn create(
        &self,
        name: &str,
        config: Option<&Path>,
        arch: Option<&str>,
        profile: Option<&str>,
    ) -> Result<MachineDetails, String> {
        validate_name(name)?;
        if config.is_some() && (arch.is_some() || profile.is_some()) {
            return Err(
                "--config tidak bisa digabung dengan --arch/--profile (konfigurasi disalin apa adanya)"
                    .into(),
            );
        }
        let dir = self.machine_dir(name);
        if dir.exists() {
            return Err(format!("machine '{}' sudah ada di {}", name, dir.display()));
        }

        let toml = match config {
            Some(path) => {
                let text = std::fs::read_to_string(path)
                    .map_err(|e| format!("cannot read '{}': {}", path.display(), e))?;
                // Validasi sebelum menyimpan: file rusak tidak boleh menjadi machine.
                EmuConfig::from_toml(&text)
                    .map_err(|e| format!("config '{}': {}", path.display(), e))?;
                text
            }
            None => template_toml(name, arch, profile),
        };

        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("buat direktori '{}': {}", dir.display(), e))?;

        let now = now_secs();
        let state = MachineState::new(name, MachineStatus::Created, now);
        write_atomic(&dir.join("machine.toml"), toml.as_bytes())?;
        write_atomic(&dir.join("state.json"), &encode_state(&state)?)?;

        self.details(name)
    }

    /// Daftar seluruh machine, urut nama. Direktori tanpa `state.json` valid
    /// dilewati dengan peringatan (bukan menggagalkan seluruh list).
    pub fn list(&self) -> Result<Vec<MachineDetails>, String> {
        if !self.root.exists() {
            return Ok(Vec::new());
        }
        let mut names: Vec<String> = Vec::new();
        let entries = std::fs::read_dir(&self.root)
            .map_err(|e| format!("baca '{}': {}", self.root.display(), e))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("baca entry: {}", e))?;
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if path.join("state.json").is_file() {
                if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                    names.push(name.to_string());
                }
            }
        }
        names.sort();

        let mut out = Vec::with_capacity(names.len());
        for name in names {
            match self.details(&name) {
                Ok(d) => {
                    // state.json harus mencerminkan nama direktori. Salinan
                    // ekspor yang diletakkan di root (state.name bercampur)
                    // tidak boleh dihitung dua kali sebagai machine terpisah.
                    if d.state.name != name {
                        eprintln!(
                            "warning: lewati '{}' (state.name='{}' tidak cocok nama direktori)",
                            name, d.state.name
                        );
                        continue;
                    }
                    out.push(d);
                }
                Err(e) => eprintln!("warning: lewati machine '{}': {}", name, e),
            }
        }
        Ok(out)
    }

    /// Periksa satu machine: state + ringkasan konfigurasi.
    pub fn details(&self, name: &str) -> Result<MachineDetails, String> {
        validate_name(name)?;
        let dir = self.machine_dir(name);
        let state = self.read_state(&dir)?;

        let cfg_path = dir.join(&state.config);
        let (architecture, profile, ram_base, ram_size) = match EmuConfig::load_file(&cfg_path) {
            Ok(cfg) => match cfg.resolve() {
                Ok(r) => (r.architecture, r.profile, r.ram_base, r.ram_size),
                Err(_) => (None, None, None, None),
            },
            Err(_) => (None, None, None, None),
        };

        Ok(MachineDetails {
            state,
            architecture,
            profile,
            ram_base,
            ram_size,
        })
    }

    fn read_state(&self, dir: &Path) -> Result<MachineState, String> {
        let state_path = dir.join("state.json");
        let text = std::fs::read_to_string(&state_path).map_err(|_| {
            format!(
                "machine '{}' tidak ditemukan (tidak ada {})",
                dir.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("<unknown>"),
                state_path.display()
            )
        })?;
        serde_json::from_str(&text)
            .map_err(|e| format!("state '{}' rusak: {}", state_path.display(), e))
    }

    /// Gandakan machine `src` menjadi `dst` (status awal `created`).
    pub fn clone_machine(&self, src: &str, dst: &str) -> Result<MachineDetails, String> {
        validate_name(src)?;
        validate_name(dst)?;
        let src_dir = self.machine_dir(src);
        if !src_dir.join("state.json").is_file() {
            return Err(format!("machine '{}' tidak ditemukan", src));
        }
        let dst_dir = self.machine_dir(dst);
        if dst_dir.exists() {
            return Err(format!(
                "machine '{}' sudah ada di {}",
                dst,
                dst_dir.display()
            ));
        }
        copy_dir(&src_dir, &dst_dir)?;

        let mut state = self.read_state(&dst_dir)?;
        let now = now_secs();
        state.name = dst.to_string();
        state.status = MachineStatus::Created;
        state.created_at = now;
        state.updated_at = now;
        self.save_state(&state)?;
        self.details(dst)
    }

    /// Ekspor direktori machine ke `dest` (direktori baru).
    pub fn export_machine(&self, name: &str, dest: &Path) -> Result<(), String> {
        validate_name(name)?;
        let src = self.machine_dir(name);
        if !src.join("state.json").is_file() {
            return Err(format!("machine '{}' tidak ditemukan", name));
        }
        if dest.exists() {
            return Err(format!("tujuan ekspor '{}' sudah ada", dest.display()));
        }
        if dest.starts_with(&src) {
            return Err("tujuan ekspor tidak boleh di dalam direktori machine".into());
        }
        copy_dir(&src, dest)
    }

    /// Impor direktori hasil ekspor menjadi machine `name`.
    pub fn import_machine(&self, src: &Path, name: &str) -> Result<MachineDetails, String> {
        validate_name(name)?;
        let cfg_path = src.join("machine.toml");
        if !cfg_path.is_file() {
            return Err(format!(
                "sumber impor '{}' tidak punya machine.toml",
                src.display()
            ));
        }
        let text = std::fs::read_to_string(&cfg_path)
            .map_err(|e| format!("cannot read '{}': {}", cfg_path.display(), e))?;
        EmuConfig::from_toml(&text)
            .map_err(|e| format!("config '{}': {}", cfg_path.display(), e))?;

        let dst = self.machine_dir(name);
        if dst.exists() {
            return Err(format!("machine '{}' sudah ada di {}", name, dst.display()));
        }
        copy_dir(src, &dst)?;

        let now = now_secs();
        let mut state = if dst.join("state.json").is_file() {
            self.read_state(&dst)?
        } else {
            MachineState::new(name, MachineStatus::Created, now)
        };
        state.name = name.to_string();
        state.status = MachineStatus::Created;
        state.created_at = now;
        state.updated_at = now;
        self.save_state(&state)?;
        self.details(name)
    }

    /// Tulis ulang `state.json` (dipakai tahap start/stop/snapshot).
    pub fn save_state(&self, state: &MachineState) -> Result<(), String> {
        let dir = self.machine_dir(&state.name);
        if !dir.is_dir() {
            return Err(format!("machine '{}' tidak ditemukan", state.name));
        }
        write_atomic(&dir.join("state.json"), &encode_state(state)?)
    }

    /// Ubah status lifecycle dan perbarui `updated_at`.
    pub fn set_status(&self, name: &str, status: MachineStatus) -> Result<MachineState, String> {
        let mut details = self.details(name)?;
        details.state.status = status;
        details.state.updated_at = now_secs();
        self.save_state(&details.state)?;
        Ok(details.state)
    }
}

/// Nama machine: ASCII alfanumerik + `-`/`_`/`.`, tidak diawali titik.
fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("nama machine kosong".into());
    }
    if name.len() > 64 {
        return Err("nama machine maksimal 64 karakter".into());
    }
    if name.starts_with('.') {
        return Err(format!("nama machine '{}' tidak boleh diawali titik", name));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(format!(
            "nama machine '{}' hanya boleh ASCII alfanumerik, '-', '_', '.'",
            name
        ));
    }
    Ok(())
}

fn template_toml(name: &str, arch: Option<&str>, profile: Option<&str>) -> String {
    let mut s = String::from("[machine]\n");
    s.push_str(&format!("name = \"{}\"\n", name));
    if let Some(a) = arch {
        s.push_str(&format!("architecture = \"{}\"\n", a));
    }
    if let Some(p) = profile {
        s.push_str(&format!("profile = \"{}\"\n", p));
    }
    s
}

fn encode_state(state: &MachineState) -> Result<Vec<u8>, String> {
    let mut json = serde_json::to_string_pretty(state)
        .map_err(|e| format!("encode state '{}': {}", state.name, e))?;
    json.push('\n');
    Ok(json.into_bytes())
}

/// Salin direktori rekursif (file biasa; symlink tidak diikuti).
fn copy_dir(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst)
        .map_err(|e| format!("buat direktori '{}': {}", dst.display(), e))?;
    let entries = std::fs::read_dir(src).map_err(|e| format!("baca '{}': {}", src.display(), e))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("baca entry '{}': {}", src.display(), e))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)
                .map_err(|e| format!("salin '{}' → '{}': {}", from.display(), to.display(), e))?;
        }
    }
    Ok(())
}

/// Tulis atomik: tmp di direktori yang sama lalu rename.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("path '{}' tanpa parent", path.display()))?;
    let tmp = parent.join(format!(
        ".{}.tmp.{}",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("file"),
        std::process::id()
    ));
    std::fs::write(&tmp, bytes).map_err(|e| format!("tulis '{}': {}", tmp.display(), e))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("rename '{}' → '{}': {}", tmp.display(), path.display(), e)
    })
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mivon_vm_{}_{}_{:?}",
            tag,
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn create_list_inspect() {
        let root = tmp("lifecycle");
        let m = Manager::new(&root);
        let d = m
            .create("vm1", None, Some("riscv64"), Some("linux"))
            .expect("create");
        assert_eq!(d.state.name, "vm1");
        assert_eq!(d.state.status, MachineStatus::Created);
        assert_eq!(d.architecture.as_deref(), Some("riscv64"));
        assert_eq!(d.profile.as_deref(), Some("linux"));
        assert!(root.join("vm1/machine.toml").is_file());
        assert!(root.join("vm1/state.json").is_file());

        let list = m.list().expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].state.name, "vm1");

        let again = m.details("vm1").expect("inspect");
        assert_eq!(again, d);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn duplicate_and_invalid_names_rejected() {
        let root = tmp("names");
        let m = Manager::new(&root);
        m.create("vm1", None, None, None).unwrap();
        assert!(m.create("vm1", None, None, None).is_err());
        assert!(m.create("../evil", None, None, None).is_err());
        assert!(m.create(".hidden", None, None, None).is_err());
        assert!(m.create("", None, None, None).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn create_from_existing_config_copies_it() {
        let root = tmp("copycfg");
        let m = Manager::new(&root);
        let src = root.join("src.meu");
        std::fs::write(
            &src,
            "[machine]\narchitecture = \"aarch64\"\n[memory]\nram = \"2MiB\"\n",
        )
        .unwrap();
        let d = m.create("vm2", Some(&src), None, None).expect("create");
        assert_eq!(d.architecture.as_deref(), Some("aarch64"));
        assert_eq!(d.ram_size, Some(2 * 1024 * 1024));
        // Config asli tetap ada; machine memakai salinan.
        assert!(src.is_file());
        assert!(root.join("vm2/machine.toml").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn config_plus_arch_is_rejected() {
        let root = tmp("conflict");
        let m = Manager::new(&root);
        let src = root.join("src.meu");
        std::fs::write(&src, "top = \"x\"\n").unwrap();
        let err = m
            .create("vm", Some(&src), Some("riscv64"), None)
            .unwrap_err();
        assert!(err.contains("tidak bisa digabung"), "pesan: {}", err);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn list_missing_root_is_empty() {
        let m = Manager::new("/nonexistent/mivon/machines");
        assert!(m.list().unwrap().is_empty());
    }

    #[test]
    fn clone_export_import_roundtrip() {
        let root = tmp("clone");
        let m = Manager::new(&root);
        m.create("vm1", None, Some("riscv64"), Some("linux"))
            .unwrap();

        let c = m.clone_machine("vm1", "vm2").expect("clone");
        assert_eq!(c.state.name, "vm2");
        assert_eq!(c.state.status, MachineStatus::Created);
        assert_eq!(c.architecture.as_deref(), Some("riscv64"));

        let export = root.join("exported-vm1");
        m.export_machine("vm1", &export).expect("export");
        assert!(export.join("machine.toml").is_file());

        let i = m.import_machine(&export, "vm3").expect("import");
        assert_eq!(i.state.name, "vm3");
        assert_eq!(i.architecture.as_deref(), Some("riscv64"));

        let names: Vec<String> = m
            .list()
            .unwrap()
            .into_iter()
            .map(|d| d.state.name)
            .collect();
        assert_eq!(names, vec!["vm1", "vm2", "vm3"]);

        // Tujuan yang sudah ada ditolak.
        assert!(m.clone_machine("vm1", "vm2").is_err());
        assert!(m.import_machine(&export, "vm3").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn export_rejects_existing_or_nested_destination() {
        let root = tmp("exportbad");
        let m = Manager::new(&root);
        m.create("vm1", None, None, None).unwrap();
        let existing = root.join("already");
        std::fs::create_dir_all(&existing).unwrap();
        assert!(m.export_machine("vm1", &existing).is_err());
        assert!(m.export_machine("vm1", &root.join("vm1/inside")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
