//! Konfigurasi emulator — file TOML terpisah, dimuat via `--config`.
//!
//! **TIDAK** memakai section `[emu]` di project file `.mivon` — ekstensi
//! `.mivon` dipakai MICD (`project/.mivon/database/`) dan file list; konfigurasi
//! emulator hidup di file sendiri (default ekstensi `.meu`) agar tidak bentrok.
//!
//! Dua bentuk didukung:
//!
//! 1. **Legacy datar** (kompatibel penuh):
//!
//!    ```toml
//!    top = "emu_soc"
//!    mode = "hybrid"
//!    cpu = "riscv32"
//!    [ram]
//!    base = 0x80000000
//!    size = 0x1000
//!    ```
//!
//! 2. **Machine profile ber-section** (lihat `doc/emulator/08-configuration.md`):
//!
//!    ```toml
//!    [machine]
//!    name = "mivon-arm64"
//!    architecture = "aarch64"
//!    profile = "android"
//!
//!    [execution]
//!    engine = "rtl"
//!    mode = "cycle"
//!    deterministic = true
//!
//!    [memory]
//!    ram = "4096MiB"
//!    rom = "64MiB"
//!
//!    [rtl]
//!    language = "systemverilog"
//!    filelist = "rtl/soc.f"
//!    ```
//!
//! Kedua bentuk boleh dicampur. Field baru menimpa field legacy pada saat
//! [`EmuConfig::resolve`].

use std::path::Path;

/// Region RAM utama (base/size — TOML integer, hex `0x...` didukung).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct RamConfig {
    pub base: u64,
    pub size: u64,
}

/// `[machine]` — identitas dan target arsitektur.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct MachineSection {
    pub name: Option<String>,
    pub architecture: Option<String>,
    pub profile: Option<String>,
}

/// `[execution]` — engine dan mode eksekusi.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct ExecutionSection {
    pub engine: Option<String>,
    pub mode: Option<String>,
    pub deterministic: Option<bool>,
}

/// `[cpu]` — implementasi CPU dan jumlah core.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct CpuSection {
    pub implementation: Option<String>,
    pub cores: Option<u32>,
    pub mmu: Option<bool>,
}

/// `[memory]` — ukuran RAM/ROM sebagai string (`"4096MiB"`, `"0x1000"`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct MemorySection {
    /// Base RAM eksplisit; bila kosong dipakai default per arsitektur.
    pub base: Option<u64>,
    /// Ukuran RAM (`"4096MiB"`, `"512MiB"`, `"0x40000000"`).
    pub ram: Option<String>,
    /// Ukuran ROM (`"64MiB"`).
    pub rom: Option<String>,
}

/// `[firmware]` — jenis firmware dan mode boot.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct FirmwareSection {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub boot_mode: Option<String>,
}

/// `[interrupt]` — controller interrupt.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct InterruptSection {
    pub controller: Option<String>,
}

/// `[storage]` — controller dan image storage.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct StorageSection {
    pub controller: Option<String>,
    pub image: Option<String>,
}

/// `[network]` — controller network.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct NetworkSection {
    pub controller: Option<String>,
}

/// `[display]` — controller dan resolusi.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct DisplaySection {
    pub controller: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// `[observability]` — trace/waveform/profiling.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct ObservabilitySection {
    pub trace: Option<bool>,
    pub waveform: Option<bool>,
    pub profiling: Option<bool>,
}

/// `[rtl]` — sumber RTL yang membentuk hardware.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct RtlSection {
    /// Bahasa: `systemverilog` (default), nanti `vhdl`/`systemc`.
    pub language: Option<String>,
    /// Daftar file eksplisit.
    #[serde(default)]
    pub files: Vec<String>,
    /// Path file `.f` berisi daftar file.
    pub filelist: Option<String>,
    #[serde(default)]
    pub incdirs: Vec<String>,
    #[serde(default)]
    pub defines: Vec<String>,
}

/// Nilai `cpu` boleh string legacy (`cpu = "riscv32"`) atau section `[cpu]`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(untagged)]
pub enum CpuSpec {
    Name(String),
    Section(CpuSection),
}

/// Nilai `firmware` boleh path legacy (`firmware = "opensbi.bin"`) atau
/// section `[firmware]` (`type = "uefi"`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(untagged)]
pub enum FirmwareSpec {
    Path(String),
    Section(FirmwareSection),
}

/// Satu device dari `[[devices]]` (Direct RTL Device).
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct EmuDeviceConfig {
    /// Nama instance/module untuk match (bila kosong: semua device RTL itu).
    pub name: Option<String>,
    /// File RTL device (informasi saja di fase ini).
    pub rtl: Option<String>,
    pub mmio: Option<u64>,
    pub size: Option<u64>,
    pub irq: Option<u32>,
}

/// Konfigurasi emulator (isi file `.meu`).
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct EmuConfig {
    // ── Legacy datar ──
    pub top: Option<String>,
    /// Mode operasi: rtl | sim | emu | hybrid | coemu.
    pub mode: Option<String>,
    /// Akurasi: functional | cycle-accurate.
    pub accuracy: Option<String>,
    pub cpu: Option<CpuSpec>,
    pub ram: Option<RamConfig>,
    pub console: Option<String>,
    #[serde(default)]
    pub block: Vec<String>,
    pub iso: Option<String>,
    pub firmware: Option<FirmwareSpec>,
    pub dtb: Option<String>,
    pub seed: Option<u64>,
    #[serde(default)]
    pub devices: Vec<EmuDeviceConfig>,

    // ── Machine profile ber-section ──
    pub machine: Option<MachineSection>,
    pub execution: Option<ExecutionSection>,
    pub memory: Option<MemorySection>,
    pub interrupt: Option<InterruptSection>,
    pub storage: Option<StorageSection>,
    pub network: Option<NetworkSection>,
    pub display: Option<DisplaySection>,
    pub observability: Option<ObservabilitySection>,
    pub rtl: Option<RtlSection>,
}

/// Konfigurasi efektif setelah resolusi legacy + section + default arsitektur.
///
/// Presedensi CLI > environment > TOML > profile > default ditangani pemanggil;
/// [`ResolvedConfig::apply_env`] menerapkan lapisan environment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedConfig {
    pub name: Option<String>,
    pub architecture: Option<String>,
    pub profile: Option<String>,
    pub engine: Option<String>,
    pub mode: Option<String>,
    pub deterministic: bool,
    pub cpu: Option<String>,
    pub cores: Option<u32>,
    pub ram_base: Option<u64>,
    pub ram_size: Option<u64>,
    pub rom_size: Option<u64>,
    pub rtl_language: Option<String>,
    pub rtl_filelist: Option<String>,
    pub rtl_files: Vec<String>,
    pub rtl_incdirs: Vec<String>,
    pub rtl_defines: Vec<String>,
}

/// Base RAM default per arsitektur (konvensi platform, bukan tebakan device).
pub fn default_ram_base(arch: Option<&str>) -> u64 {
    match arch.map(|a| a.to_ascii_lowercase()) {
        Some(a) if a.starts_with("riscv") || a == "rv32" || a == "rv64" => 0x8000_0000,
        Some(a) if a.starts_with("aarch64") || a.starts_with("arm64") || a.starts_with("arm") => {
            0x4000_0000
        }
        _ => 0,
    }
}

/// Parse ukuran byte: `"4096MiB"`, `"64M"`, `"0x1000"`, `"1024"`.
///
/// Suffix biner (1 KiB = 1024 B): `k/kb/kib`, `m/mb/mib`, `g/gb/gib`,
/// `t/tb/tib`. Tanpa suffix = byte.
pub fn parse_size(s: &str) -> Result<u64, String> {
    let t = s.trim();
    if t.is_empty() {
        return Err("ukuran kosong".into());
    }
    let (num, suffix) = split_size(t);
    if num.is_empty() {
        return Err(format!("ukuran '{}' tidak valid", s));
    }
    let value: u64 = if let Some(hex) = num.strip_prefix("0x").or_else(|| num.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).map_err(|_| format!("hex '{}' tidak valid", num))?
    } else {
        num.parse::<u64>()
            .map_err(|_| format!("angka '{}' tidak valid", num))?
    };
    let mult: u64 = match suffix.to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "k" | "kb" | "kib" => 1024,
        "m" | "mb" | "mib" => 1024 * 1024,
        "g" | "gb" | "gib" => 1024 * 1024 * 1024,
        "t" | "tb" | "tib" => 1024u64 * 1024 * 1024 * 1024,
        other => return Err(format!("suffix ukuran '{}' tidak dikenal", other)),
    };
    value
        .checked_mul(mult)
        .ok_or_else(|| format!("ukuran '{}' overflow", s))
}

/// Pisahkan bagian angka dan suffix (`"4096MiB"` → `("4096", "MiB")`).
fn split_size(t: &str) -> (&str, &str) {
    let bytes = t.as_bytes();
    let mut i = 0;
    if t.len() >= 2 && (t.starts_with("0x") || t.starts_with("0X")) {
        i = 2;
        while i < bytes.len() && (bytes[i] as char).is_ascii_hexdigit() {
            i += 1;
        }
    } else {
        while i < bytes.len() && (bytes[i] as char).is_ascii_digit() {
            i += 1;
        }
    }
    (&t[..i], t[i..].trim())
}

fn parse_bool(v: &str) -> Result<bool, String> {
    match v.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        other => Err(format!("nilai boolean '{}' tidak dikenal", other)),
    }
}

/// Override dari environment (lapisan di atas TOML, di bawah CLI).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvOverrides {
    pub engine: Option<String>,
    pub mode: Option<String>,
    pub architecture: Option<String>,
    pub profile: Option<String>,
    pub deterministic: Option<bool>,
}

/// Baca override `MIVON_*` lewat `get` (disuntikkan agar mudah diuji).
pub fn env_overrides(get: impl Fn(&str) -> Option<String>) -> Result<EnvOverrides, String> {
    Ok(EnvOverrides {
        engine: get("MIVON_ENGINE"),
        mode: get("MIVON_EXEC_MODE"),
        architecture: get("MIVON_ARCH"),
        profile: get("MIVON_MACHINE"),
        deterministic: match get("MIVON_DETERMINISTIC") {
            Some(v) => Some(parse_bool(&v)?),
            None => None,
        },
    })
}

impl EmuConfig {
    /// Load konfigurasi dari file TOML.
    pub fn load_file(path: &Path) -> Result<Self, String> {
        let content = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read '{}': {}", path.display(), e))?;
        Self::from_toml(&content).map_err(|e| format!("config '{}': {}", path.display(), e))
    }

    /// Parse konten TOML menjadi `EmuConfig`.
    pub fn from_toml(content: &str) -> Result<Self, String> {
        toml::from_str(content).map_err(|e| format!("TOML: {}", e))
    }

    /// Gabungkan bentuk legacy + section menjadi konfigurasi efektif.
    ///
    /// Section baru menang atas field legacy. Ukuran RAM dari `[memory]`
    /// diparse; base diambil dari `[memory].base`, lalu `[ram].base`, lalu
    /// default per arsitektur (setelah override environment diterapkan).
    pub fn resolve(&self) -> Result<ResolvedConfig, String> {
        self.resolve_with(&EnvOverrides::default())
    }

    /// [`EmuConfig::resolve`] dengan override environment yang sudah dibaca.
    pub fn resolve_with(&self, env: &EnvOverrides) -> Result<ResolvedConfig, String> {
        let arch = env
            .architecture
            .clone()
            .or_else(|| self.machine.as_ref().and_then(|m| m.architecture.clone()));

        let cpu = match &self.cpu {
            Some(CpuSpec::Name(n)) => Some(n.clone()),
            Some(CpuSpec::Section(c)) => c.implementation.clone(),
            None => None,
        };
        let cores = match &self.cpu {
            Some(CpuSpec::Section(c)) => c.cores,
            _ => None,
        };

        let (ram_base, ram_size) = match &self.memory {
            Some(mem) if mem.ram.is_some() => {
                let size = parse_size(mem.ram.as_deref().unwrap_or_default())?;
                let base = mem
                    .base
                    .or_else(|| self.ram.as_ref().map(|r| r.base))
                    .unwrap_or_else(|| default_ram_base(arch.as_deref()));
                (Some(base), Some(size))
            }
            _ => match self.ram {
                Some(r) => (Some(r.base), Some(r.size)),
                None => (None, None),
            },
        };

        let rom_size = match &self.memory {
            Some(mem) => match &mem.rom {
                Some(rom) => Some(parse_size(rom)?),
                None => None,
            },
            None => None,
        };

        let (rtl_language, rtl_filelist, rtl_files, rtl_incdirs, rtl_defines) = match &self.rtl {
            Some(r) => (
                r.language.clone(),
                r.filelist.clone(),
                r.files.clone(),
                r.incdirs.clone(),
                r.defines.clone(),
            ),
            None => (None, None, Vec::new(), Vec::new(), Vec::new()),
        };

        Ok(ResolvedConfig {
            name: self
                .machine
                .as_ref()
                .and_then(|m| m.name.clone())
                .or_else(|| self.top.clone()),
            architecture: arch,
            profile: env
                .profile
                .clone()
                .or_else(|| self.machine.as_ref().and_then(|m| m.profile.clone())),
            engine: env
                .engine
                .clone()
                .or_else(|| self.execution.as_ref().and_then(|e| e.engine.clone())),
            mode: env
                .mode
                .clone()
                .or_else(|| self.execution.as_ref().and_then(|e| e.mode.clone()))
                .or_else(|| self.mode.clone()),
            deterministic: env
                .deterministic
                .or_else(|| self.execution.as_ref().and_then(|e| e.deterministic))
                .unwrap_or(false),
            cpu,
            cores,
            ram_base,
            ram_size,
            rom_size,
            rtl_language,
            rtl_filelist,
            rtl_files,
            rtl_incdirs,
            rtl_defines,
        })
    }

    /// [`EmuConfig::resolve`] + lapisan environment (`MIVON_*`).
    pub fn resolve_with_env(&self) -> Result<ResolvedConfig, String> {
        let env = env_overrides(|k| std::env::var(k).ok())?;
        self.resolve_with(&env)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CFG: &str = r#"
top = "emu_soc"
mode = "hybrid"
accuracy = "functional"
cpu = "riscv32"
console = "pty"
block = ["rootfs.img", "data.img"]
iso = "debian-riscv64.iso"
firmware = "opensbi.bin"
dtb = "board.dts"
seed = 12345

[ram]
base = 0x80000000
size = 0x40000000

[[devices]]
name = "u_uart"
rtl = "uart.sv"
mmio = 0x10000000
size = 0x1000
irq = 5

[[devices]]
name = "u_timer"
mmio = 0x20000000
size = 0x100
"#;

    const PROFILE: &str = r#"
[machine]
name = "mivon-android-arm64"
architecture = "aarch64"
profile = "android"

[execution]
engine = "rtl"
mode = "cycle"
deterministic = true

[cpu]
implementation = "mivon-aarch64"
cores = 4
mmu = true

[memory]
ram = "4096MiB"
rom = "64MiB"

[firmware]
type = "uefi"
boot_mode = "normal"

[interrupt]
controller = "gic"

[storage]
controller = "virtio-blk"
image = "android-system.img"

[network]
controller = "virtio-net"

[display]
controller = "framebuffer"
width = 1280
height = 720

[observability]
trace = true
waveform = false
profiling = true

[rtl]
language = "systemverilog"
files = ["rtl/alu.sv"]
filelist = "rtl/soc.f"
incdirs = ["rtl/include"]
defines = ["SYNTHESIS"]
"#;

    fn cpu_name(cfg: &EmuConfig) -> Option<&str> {
        match &cfg.cpu {
            Some(CpuSpec::Name(n)) => Some(n.as_str()),
            Some(CpuSpec::Section(c)) => c.implementation.as_deref(),
            None => None,
        }
    }

    #[test]
    fn test_parse_full_config() {
        let cfg = EmuConfig::from_toml(CFG).expect("parse");
        assert_eq!(cfg.top.as_deref(), Some("emu_soc"));
        assert_eq!(cfg.mode.as_deref(), Some("hybrid"));
        assert_eq!(cfg.accuracy.as_deref(), Some("functional"));
        assert_eq!(cpu_name(&cfg), Some("riscv32"));
        assert_eq!(cfg.console.as_deref(), Some("pty"));
        assert_eq!(
            cfg.block,
            vec!["rootfs.img".to_string(), "data.img".to_string()]
        );
        assert_eq!(cfg.iso.as_deref(), Some("debian-riscv64.iso"));
        assert_eq!(cfg.firmware, Some(FirmwareSpec::Path("opensbi.bin".into())));
        assert_eq!(cfg.dtb.as_deref(), Some("board.dts"));
        assert_eq!(cfg.seed, Some(12345));
        // Hex integer TOML → u64.
        let ram = cfg.ram.expect("ram");
        assert_eq!(ram.base, 0x8000_0000);
        assert_eq!(ram.size, 0x4000_0000);
    }

    #[test]
    fn test_parse_devices() {
        let cfg = EmuConfig::from_toml(CFG).expect("parse");
        assert_eq!(cfg.devices.len(), 2);
        let uart = &cfg.devices[0];
        assert_eq!(uart.name.as_deref(), Some("u_uart"));
        assert_eq!(uart.rtl.as_deref(), Some("uart.sv"));
        assert_eq!(uart.mmio, Some(0x1000_0000));
        assert_eq!(uart.size, Some(0x1000));
        assert_eq!(uart.irq, Some(5));
        let timer = &cfg.devices[1];
        assert_eq!(timer.name.as_deref(), Some("u_timer"));
        assert_eq!(timer.mmio, Some(0x2000_0000));
        assert_eq!(timer.irq, None);
    }

    #[test]
    fn test_parse_minimal_config() {
        let cfg = EmuConfig::from_toml("top = \"bare\"\n").expect("parse");
        assert_eq!(cfg.top.as_deref(), Some("bare"));
        assert_eq!(
            cfg,
            EmuConfig {
                top: Some("bare".into()),
                ..Default::default()
            }
        );
    }

    #[test]
    fn test_parse_empty() {
        let cfg = EmuConfig::from_toml("").expect("parse kosong");
        assert_eq!(cfg, EmuConfig::default());
    }

    #[test]
    fn test_parse_invalid_toml_errors() {
        assert!(EmuConfig::from_toml("ram = { base = \"x\" }").is_err());
        assert!(EmuConfig::from_toml("[[[bad").is_err());
    }

    #[test]
    fn test_parse_machine_profile_sections() {
        let cfg = EmuConfig::from_toml(PROFILE).expect("parse profile");
        let m = cfg.machine.as_ref().expect("machine");
        assert_eq!(m.name.as_deref(), Some("mivon-android-arm64"));
        assert_eq!(m.architecture.as_deref(), Some("aarch64"));
        assert_eq!(m.profile.as_deref(), Some("android"));

        let e = cfg.execution.as_ref().expect("execution");
        assert_eq!(e.engine.as_deref(), Some("rtl"));
        assert_eq!(e.mode.as_deref(), Some("cycle"));
        assert_eq!(e.deterministic, Some(true));

        let c = match cfg.cpu.as_ref().expect("cpu") {
            CpuSpec::Section(c) => c,
            CpuSpec::Name(_) => panic!("cpu harus section"),
        };
        assert_eq!(c.implementation.as_deref(), Some("mivon-aarch64"));
        assert_eq!(c.cores, Some(4));
        assert_eq!(c.mmu, Some(true));

        assert_eq!(
            cfg.firmware,
            Some(FirmwareSpec::Section(FirmwareSection {
                kind: Some("uefi".into()),
                boot_mode: Some("normal".into()),
            }))
        );

        let rtl = cfg.rtl.as_ref().expect("rtl");
        assert_eq!(rtl.language.as_deref(), Some("systemverilog"));
        assert_eq!(rtl.files, vec!["rtl/alu.sv".to_string()]);
        assert_eq!(rtl.filelist.as_deref(), Some("rtl/soc.f"));
        assert_eq!(rtl.incdirs, vec!["rtl/include".to_string()]);
        assert_eq!(rtl.defines, vec!["SYNTHESIS".to_string()]);
    }

    #[test]
    fn test_parse_size_variants() {
        assert_eq!(parse_size("1024").unwrap(), 1024);
        assert_eq!(parse_size("0x1000").unwrap(), 0x1000);
        assert_eq!(parse_size("1KiB").unwrap(), 1024);
        assert_eq!(parse_size("4MiB").unwrap(), 4 * 1024 * 1024);
        assert_eq!(parse_size("2G").unwrap(), 2 * 1024 * 1024 * 1024);
        assert_eq!(parse_size(" 64 MiB ").unwrap(), 64 * 1024 * 1024);
        assert!(parse_size("").is_err());
        assert!(parse_size("12XiB").is_err());
        assert!(parse_size("abc").is_err());
    }

    #[test]
    fn test_resolve_profile_prefers_sections() {
        let cfg = EmuConfig::from_toml(PROFILE).expect("parse");
        let r = cfg.resolve().expect("resolve");
        assert_eq!(r.name.as_deref(), Some("mivon-android-arm64"));
        assert_eq!(r.architecture.as_deref(), Some("aarch64"));
        assert_eq!(r.profile.as_deref(), Some("android"));
        assert_eq!(r.engine.as_deref(), Some("rtl"));
        assert_eq!(r.mode.as_deref(), Some("cycle"));
        assert!(r.deterministic);
        assert_eq!(r.cpu.as_deref(), Some("mivon-aarch64"));
        assert_eq!(r.cores, Some(4));
        // ARM default base 0x4000_0000, ukuran dari string.
        assert_eq!(r.ram_base, Some(0x4000_0000));
        assert_eq!(r.ram_size, Some(4096 * 1024 * 1024));
        assert_eq!(r.rom_size, Some(64 * 1024 * 1024));
        assert_eq!(r.rtl_filelist.as_deref(), Some("rtl/soc.f"));
    }

    #[test]
    fn test_resolve_legacy_ram_and_new_size() {
        // Section [memory] menang atas [ram]; base diambil dari [ram].
        let src = r#"
top = "legacy"
cpu = "riscv64"
[ram]
base = 0x80000000
size = 0x1000
[memory]
ram = "8MiB"
"#;
        let cfg = EmuConfig::from_toml(src).expect("parse");
        let r = cfg.resolve().expect("resolve");
        assert_eq!(r.cpu.as_deref(), Some("riscv64"));
        assert_eq!(r.ram_base, Some(0x8000_0000));
        assert_eq!(r.ram_size, Some(8 * 1024 * 1024));
        // Tanpa [memory].rom → None.
        assert_eq!(r.rom_size, None);
    }

    #[test]
    fn test_resolve_default_base_per_arch() {
        let src = r#"
[machine]
architecture = "riscv64"
[memory]
ram = "1MiB"
"#;
        let cfg = EmuConfig::from_toml(src).expect("parse");
        let r = cfg.resolve().expect("resolve");
        assert_eq!(r.ram_base, Some(0x8000_0000));

        let src_x86 = r#"
[machine]
architecture = "x86_64"
[memory]
ram = "1MiB"
"#;
        let cfg = EmuConfig::from_toml(src_x86).expect("parse");
        assert_eq!(cfg.resolve().unwrap().ram_base, Some(0));
    }

    #[test]
    fn test_env_overrides_toml() {
        let cfg = EmuConfig::from_toml(PROFILE).expect("parse");
        let env = env_overrides(|k| match k {
            "MIVON_ENGINE" => Some("functional".to_string()),
            "MIVON_EXEC_MODE" => Some("debug".to_string()),
            "MIVON_ARCH" => Some("riscv64".to_string()),
            "MIVON_MACHINE" => Some("linux".to_string()),
            "MIVON_DETERMINISTIC" => Some("0".to_string()),
            _ => None,
        })
        .expect("baca env");
        let r = cfg.resolve_with(&env).expect("resolve");
        assert_eq!(r.engine.as_deref(), Some("functional"));
        assert_eq!(r.mode.as_deref(), Some("debug"));
        assert_eq!(r.architecture.as_deref(), Some("riscv64"));
        assert_eq!(r.profile.as_deref(), Some("linux"));
        assert!(!r.deterministic);
        // Base RAM dihitung SETELAH arch dioverride → default riscv.
        assert_eq!(r.ram_base, Some(0x8000_0000));
    }

    #[test]
    fn test_env_invalid_bool_errors() {
        let err = env_overrides(|k| (k == "MIVON_DETERMINISTIC").then(|| "mungkin".to_string()))
            .unwrap_err();
        assert!(err.contains("boolean"), "pesan: {}", err);
    }

    #[test]
    fn test_unknown_fields_are_ignored() {
        // Skema baru tidak boleh memutus file lama / field masa depan.
        let cfg = EmuConfig::from_toml("top = \"x\"\nfuture_field = 1\n").expect("parse");
        assert_eq!(cfg.top.as_deref(), Some("x"));
    }
}
