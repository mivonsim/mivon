//! Derivasi data nyata untuk workspace VM (halaman 35–50).
//!
//! Sumber data:
//! - Hardware model: `mivon_vm::mhir::extract` dari `IrDesign` hasil compile
//!   (clock/reset/register/memory/device/address map + back-pointer RTL).
//! - Instance VM: `mivon_vm::Manager` pada `<project>/.mivon/machines`.
//! - Runtime: interpreter `mivon_vm::machine::Machine` (RV32/RV64) dengan
//!   boot image ELF/raw dari project; snapshot format `MIVSNAP1`.
//! - Device tree: dibangun dari hardware model + konfigurasi machine; ekspor
//!   FDT memakai `mivon_vm::dts::FdtBuilder`.
//!
//! Tidak ada nilai dummy: bila sumber tidak ada, field `None`/kosong dan UI
//! menampilkan `—` atau empty state jujur.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use mivon_core::intern::Symbol;
use mivon_ir::IrDesign;
use mivon_vm::config::{CpuSpec, EmuConfig, FirmwareSpec, ResolvedConfig};
use mivon_vm::cpu::{CpuCore, Rv32Cpu, Rv64Cpu};
use mivon_vm::dts::FdtBuilder;
use mivon_vm::elf::{load_elf, parse_elf};
use mivon_vm::machine::{Machine, MachineResult};
use mivon_vm::manager::Manager;
use mivon_vm::mem::{MemoryMap, RamRegion, RegionKind};
use mivon_vm::mhir::types::MemoryKind;
use mivon_vm::mhir::{self, DeviceKind, MhirDesign, PortDir};
use mivon_vm::snapshot::MachineSnapshot;
use mivon_vm::state::MachineStatus;
use mivon_vm::transaction::BusTransaction;

use crate::derive::vm_devices;
use crate::state::GuiState;

// ───────────────────────── Mode & kontrak akurasi ─────────────────────────

/// Mode eksekusi VM + label akurasi (doc/design_gui/12-vm-overview.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VmExecMode {
    RtlAccurate,
    #[default]
    Functional,
    Fast,
    Debug,
}

impl VmExecMode {
    pub fn badge(self) -> &'static str {
        match self {
            VmExecMode::RtlAccurate => "RTL-ACCURATE",
            VmExecMode::Functional => "FUNCTIONAL",
            VmExecMode::Fast => "FAST",
            VmExecMode::Debug => "DEBUG",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            VmExecMode::RtlAccurate => "RTL-Accurate",
            VmExecMode::Functional => "Functional",
            VmExecMode::Fast => "Fast Virtualization",
            VmExecMode::Debug => "Debug Mode",
        }
    }

    pub fn accuracy(self) -> &'static str {
        match self {
            VmExecMode::RtlAccurate => "cycle-accurate terhadap elaborated RTL",
            VmExecMode::Functional => "ISA/register/memory benar; timing tidak dijamin",
            VmExecMode::Fast => "dioptimalkan — bukan cycle-accurate",
            VmExecMode::Debug => "inspeksi state hardware & software",
        }
    }

    /// Mode dari konfigurasi mesin (section `[execution]` / field legacy).
    pub fn from_config(cfg: &EmuConfig, resolved: Option<&ResolvedConfig>) -> Self {
        let mut parts: Vec<String> = Vec::new();
        if let Some(r) = resolved {
            if let Some(e) = &r.engine {
                parts.push(e.clone());
            }
            if let Some(m) = &r.mode {
                parts.push(m.clone());
            }
        }
        if let Some(e) = cfg.execution.as_ref().and_then(|e| e.engine.clone()) {
            parts.push(e);
        }
        if let Some(m) = cfg.execution.as_ref().and_then(|e| e.mode.clone()) {
            parts.push(m);
        }
        if let Some(m) = &cfg.mode {
            parts.push(m.clone());
        }
        if let Some(a) = &cfg.accuracy {
            parts.push(a.clone());
        }
        let joined = parts.join(" ").to_ascii_lowercase();
        if joined.contains("debug") {
            VmExecMode::Debug
        } else if joined.contains("fast") || joined.contains("jit") {
            VmExecMode::Fast
        } else if joined.contains("rtl") || joined.contains("cycle") {
            VmExecMode::RtlAccurate
        } else {
            VmExecMode::Functional
        }
    }

    /// Mode efektif runtime GUI. Interpreter `Machine` (RV32/RV64) adalah
    /// fungsional — tidak boleh mengklaim cycle-accurate terhadap RTL.
    pub fn effective_runtime(configured: VmExecMode) -> VmExecMode {
        match configured {
            VmExecMode::Debug => VmExecMode::Debug,
            _ => VmExecMode::Functional,
        }
    }
}

// ───────────────────────── Model data VM ─────────────────────────

#[derive(Debug, Clone, Default)]
pub struct VmCpuModel {
    pub name: String,
    pub module: String,
    pub arch: String,
    pub isa: String,
    pub width: usize,
    pub regs: usize,
    pub features: String,
    pub back: String,
}

#[derive(Debug, Clone, Default)]
pub struct VmDeviceRow {
    pub name: String,
    pub module: String,
    pub kind: String,
    pub base: Option<u64>,
    pub size: Option<u64>,
    pub irq: Option<u32>,
    pub ports: Vec<(String, String, usize)>,
    pub back: String,
    pub state: String,
    pub source: String,
}

#[derive(Debug, Clone, Default)]
pub struct VmMemoryRow {
    pub name: String,
    pub kind: String,
    pub base: Option<u64>,
    pub size: Option<u64>,
    pub elem_width: usize,
    pub depth: usize,
    pub source: String,
    pub used: Option<u64>,
    pub attr: String,
    pub back: String,
}

#[derive(Debug, Clone, Default)]
pub struct VmClockRow {
    pub name: String,
    pub edge: String,
    pub hier: Option<String>,
    pub freq: String,
    pub period: String,
    pub source: String,
    pub affected: usize,
}

#[derive(Debug, Clone, Default)]
pub struct VmResetRow {
    pub signal: String,
    pub polarity: String,
    pub async_: bool,
    pub asserted: String,
    pub affected: usize,
}

#[derive(Debug, Clone, Default)]
pub struct VmRegisterRow {
    pub name: String,
    pub width: usize,
    pub clock: Option<String>,
    pub reset: Option<String>,
    pub back: String,
}

#[derive(Debug, Clone, Default)]
pub struct VmHardwareModel {
    pub has_design: bool,
    pub top: String,
    pub source_file: Option<String>,
    pub module_count: usize,
    pub signal_count: usize,
    pub cpu: Option<VmCpuModel>,
    pub devices: Vec<VmDeviceRow>,
    pub memories: Vec<VmMemoryRow>,
    pub address_map: Vec<(String, u64, u64)>,
    pub clocks: Vec<VmClockRow>,
    pub resets: Vec<VmResetRow>,
    pub registers: Vec<VmRegisterRow>,
    pub registers_total: usize,
    pub mhir_text: String,
}

#[derive(Debug, Clone, Default)]
pub struct VmConfigDeviceRow {
    pub name: String,
    pub mmio: Option<u64>,
    pub size: Option<u64>,
    pub irq: Option<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct VmMachineRow {
    pub name: String,
    pub status: String,
    pub status_running: bool,
    pub status_created: bool,
    pub mode_config: VmExecMode,
    pub mode_effective: VmExecMode,
    pub architecture: String,
    pub profile: String,
    pub cpu: String,
    pub ram_base: Option<u64>,
    pub ram_size: Option<u64>,
    pub rom_size: Option<u64>,
    pub devices: usize,
    pub snapshots: usize,
    pub dir: PathBuf,
    pub config_path: PathBuf,
    pub config_error: Option<String>,
    pub exec_engine: String,
    pub exec_mode: String,
    pub deterministic: bool,
    pub cores: Option<u32>,
    pub mmu: Option<bool>,
    pub firmware: Option<String>,
    pub iso: Option<String>,
    pub storage_controller: Option<String>,
    pub storage_image: Option<String>,
    pub network_controller: Option<String>,
    pub block: Vec<String>,
    pub config_devices: Vec<VmConfigDeviceRow>,
    pub dtb: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct VmSnapshotRow {
    pub name: String,
    pub file_name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub steps: u64,
    pub cycles: u64,
    pub created: String,
    pub mode: Option<VmExecMode>,
    pub hw_rev: Option<u64>,
    pub valid: bool,
    pub error: Option<String>,
    pub regions: Vec<(String, u64, u64, usize)>,
    pub devices: Vec<(String, u64, u64, usize)>,
}

#[derive(Debug, Clone, Default)]
pub struct VmBootImageRow {
    pub name: String,
    pub path: PathBuf,
    pub kind: String,
    pub size: u64,
    pub entry: Option<u64>,
    pub load_addr: Option<u64>,
    pub checksum: Option<String>,
    pub valid: bool,
    pub error: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Default)]
pub struct VmTreeNode {
    pub path: String,
    pub name: String,
    pub depth: usize,
    pub compatible: Option<String>,
    pub reg: Option<(u64, u64)>,
    pub interrupts: Option<u32>,
    pub clocks: Vec<String>,
    pub status: String,
    pub device_type: Option<String>,
    pub children: Vec<VmTreeNode>,
}

#[derive(Debug, Clone, Default)]
pub struct VmData {
    pub hardware: VmHardwareModel,
    pub machines: Vec<VmMachineRow>,
    pub selected: Option<VmMachineRow>,
    pub snapshots: Vec<VmSnapshotRow>,
    pub boot_images: Vec<VmBootImageRow>,
    pub tree: Option<VmTreeNode>,
    pub manager_root: PathBuf,
    pub error: Option<String>,
}

/// Tab Hardware Debugger (halaman 48).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VmDebugTab {
    #[default]
    Registers,
    Memory,
    Interrupts,
    BusTrace,
}

impl VmDebugTab {
    pub const ALL: [VmDebugTab; 4] = [
        VmDebugTab::Registers,
        VmDebugTab::Memory,
        VmDebugTab::Interrupts,
        VmDebugTab::BusTrace,
    ];

    pub fn label(self) -> &'static str {
        match self {
            VmDebugTab::Registers => "Registers",
            VmDebugTab::Memory => "Memory",
            VmDebugTab::Interrupts => "Interrupts",
            VmDebugTab::BusTrace => "Bus trace",
        }
    }
}

/// Status runtime VM di GUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VmRunState {
    #[default]
    Stopped,
    Running,
    Paused,
    Halted,
}

impl VmRunState {
    pub fn label(self) -> &'static str {
        match self {
            VmRunState::Stopped => "stopped",
            VmRunState::Running => "running",
            VmRunState::Paused => "paused",
            VmRunState::Halted => "halted",
        }
    }
}

// ───────────────────────── Helper format ─────────────────────────

pub fn fmt_size(bytes: u64) -> String {
    const K: f64 = 1024.0;
    let b = bytes as f64;
    if b >= K * K * K {
        format!("{:.1} GiB", b / (K * K * K))
    } else if b >= K * K {
        format!("{:.1} MiB", b / (K * K))
    } else if b >= K {
        format!("{:.0} KiB", b / K)
    } else {
        format!("{} B", bytes)
    }
}

pub fn hex_addr(v: u64) -> String {
    format!("0x{:08x}", v)
}

fn fmt_epoch_hms(secs: u64) -> String {
    let h = (secs / 3600) % 24;
    let m = (secs / 60) % 60;
    let s = secs % 60;
    format!("{:02}:{:02}:{:02}", h, m, s)
}

pub fn machines_root(project_root: Option<&Path>) -> PathBuf {
    match project_root {
        Some(root) => root.join(".mivon").join("machines"),
        None => PathBuf::from(".mivon").join("machines"),
    }
}

// ───────────────────────── Manager / mesin ─────────────────────────

fn load_machine_config(
    dir: &Path,
    config_name: &str,
) -> (Option<EmuConfig>, Option<ResolvedConfig>, Option<String>) {
    let path = dir.join(config_name);
    match EmuConfig::load_file(&path) {
        Ok(cfg) => {
            let resolved = cfg.resolve().ok();
            (Some(cfg), resolved, None)
        }
        Err(e) => (None, None, Some(e)),
    }
}

fn firmware_path(cfg: &EmuConfig) -> Option<String> {
    cfg.firmware.as_ref().and_then(|f| match f {
        FirmwareSpec::Path(p) => Some(p.clone()),
        FirmwareSpec::Section(s) => s.kind.clone(),
    })
}

fn count_snapshots(dir: &Path) -> usize {
    let snap_dir = dir.join("snapshots");
    std::fs::read_dir(snap_dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    e.path()
                        .extension()
                        .and_then(|x| x.to_str())
                        .map(|x| x.eq_ignore_ascii_case("mivsnap"))
                        .unwrap_or(false)
                })
                .count()
        })
        .unwrap_or(0)
}

fn row_from_details(mgr: &Manager, d: mivon_vm::MachineDetails) -> VmMachineRow {
    let dir = mgr.machine_dir(&d.state.name);
    let (cfg, resolved, cfg_err) = load_machine_config(&dir, &d.state.config);
    let mode_config = cfg
        .as_ref()
        .map(|c| VmExecMode::from_config(c, resolved.as_ref()))
        .unwrap_or(VmExecMode::Functional);
    let architecture = d
        .architecture
        .clone()
        .or_else(|| {
            cfg.as_ref()
                .and_then(|c| c.machine.as_ref())
                .and_then(|m| m.architecture.clone())
        })
        .or_else(|| resolved.as_ref().and_then(|r| r.cpu.clone()))
        .unwrap_or_else(|| "—".to_string());
    let profile = d
        .profile
        .clone()
        .or_else(|| {
            cfg.as_ref()
                .and_then(|c| c.machine.as_ref())
                .and_then(|m| m.profile.clone())
        })
        .unwrap_or_else(|| "—".to_string());
    let cpu = resolved
        .as_ref()
        .and_then(|r| r.cpu.clone())
        .unwrap_or_else(|| architecture.clone());

    let mut devices = 0usize;
    let mut config_devices = Vec::new();
    if let Some(c) = &cfg {
        for dev in &c.devices {
            config_devices.push(VmConfigDeviceRow {
                name: dev.name.clone().unwrap_or_else(|| "—".to_string()),
                mmio: dev.mmio,
                size: dev.size,
                irq: dev.irq,
            });
        }
    }
    devices += config_devices.len();

    VmMachineRow {
        name: d.state.name.clone(),
        status: d.state.status.label().to_string(),
        status_running: d.state.status == MachineStatus::Running,
        status_created: d.state.status == MachineStatus::Created,
        mode_config,
        mode_effective: VmExecMode::effective_runtime(mode_config),
        architecture,
        profile,
        cpu,
        ram_base: d.ram_base.or(resolved.as_ref().and_then(|r| r.ram_base)),
        ram_size: d.ram_size.or(resolved.as_ref().and_then(|r| r.ram_size)),
        rom_size: resolved.as_ref().and_then(|r| r.rom_size),
        devices,
        snapshots: count_snapshots(&dir),
        dir: dir.clone(),
        config_path: dir.join(&d.state.config),
        config_error: cfg_err,
        exec_engine: resolved
            .as_ref()
            .and_then(|r| r.engine.clone())
            .or_else(|| {
                cfg.as_ref()
                    .and_then(|c| c.execution.as_ref())
                    .and_then(|e| e.engine.clone())
            })
            .unwrap_or_else(|| "—".to_string()),
        exec_mode: resolved
            .as_ref()
            .and_then(|r| r.mode.clone())
            .or_else(|| {
                cfg.as_ref()
                    .and_then(|c| c.execution.as_ref())
                    .and_then(|e| e.mode.clone())
            })
            .or_else(|| cfg.as_ref().and_then(|c| c.mode.clone()))
            .unwrap_or_else(|| "—".to_string()),
        deterministic: resolved
            .as_ref()
            .map(|r| r.deterministic)
            .or_else(|| {
                cfg.as_ref()
                    .and_then(|c| c.execution.as_ref())
                    .and_then(|e| e.deterministic)
            })
            .unwrap_or(false),
        cores: resolved.as_ref().and_then(|r| r.cores).or_else(|| {
            match cfg.as_ref().and_then(|c| c.cpu.as_ref()) {
                Some(CpuSpec::Section(c)) => c.cores,
                _ => None,
            }
        }),
        mmu: cfg.as_ref().and_then(|c| match c.cpu.as_ref() {
            Some(CpuSpec::Section(s)) => s.mmu,
            _ => None,
        }),
        firmware: cfg.as_ref().and_then(firmware_path),
        iso: cfg.as_ref().and_then(|c| c.iso.clone()),
        storage_controller: cfg
            .as_ref()
            .and_then(|c| c.storage.as_ref())
            .and_then(|s| s.controller.clone()),
        storage_image: cfg
            .as_ref()
            .and_then(|c| c.storage.as_ref())
            .and_then(|s| s.image.clone()),
        network_controller: cfg
            .as_ref()
            .and_then(|c| c.network.as_ref())
            .and_then(|n| n.controller.clone()),
        block: cfg.as_ref().map(|c| c.block.clone()).unwrap_or_default(),
        config_devices,
        dtb: cfg.as_ref().and_then(|c| c.dtb.clone()),
    }
}

pub fn list_machines(project_root: Option<&Path>) -> Result<Vec<VmMachineRow>, String> {
    let root = machines_root(project_root);
    let mgr = Manager::new(&root);
    let details = mgr.list()?;
    let mut rows: Vec<VmMachineRow> = details
        .into_iter()
        .map(|d| row_from_details(&mgr, d))
        .collect();
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(rows)
}

/// Buat machine baru dengan konfigurasi template yang bisa dijalankan
/// (RAM/ROM/CPU/mode). `Manager::create` dipakai agar validasi & state.json
/// konsisten dengan CLI.
#[allow(clippy::too_many_arguments)]
pub fn create_machine(
    project_root: Option<&Path>,
    name: &str,
    arch: &str,
    profile: &str,
    ram_base: u64,
    ram_size: u64,
    rom_size: u64,
    mode: &str,
) -> Result<(), String> {
    let root = machines_root(project_root);
    let cfg_text = format!(
        "[machine]\nname = \"{}\"\narchitecture = \"{}\"\nprofile = \"{}\"\n\n\
         [execution]\nengine = \"interpreter\"\nmode = \"{}\"\ndeterministic = true\n\n\
         [cpu]\nimplementation = \"{}\"\ncores = 1\n\n\
         [memory]\nbase = 0x{:x}\nram = \"{}B\"\nrom = \"{}B\"\n",
        name, arch, profile, mode, arch, ram_base, ram_size, rom_size
    );
    let tmp =
        std::env::temp_dir().join(format!("mivon-gui-vm-{}-{}.toml", std::process::id(), name));
    std::fs::write(&tmp, cfg_text).map_err(|e| format!("tulis config sementara: {}", e))?;
    let mgr = Manager::new(&root);
    let res = mgr.create(name, Some(&tmp), None, None);
    let _ = std::fs::remove_file(&tmp);
    res.map(|_| ())
}

pub fn clone_machine(project_root: Option<&Path>, src: &str, dst: &str) -> Result<(), String> {
    let root = machines_root(project_root);
    let mgr = Manager::new(&root);
    mgr.clone_machine(src, dst).map(|_| ())
}

pub fn delete_machine(project_root: Option<&Path>, name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 64
        || name.starts_with('.')
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(format!("nama machine '{}' tidak valid", name));
    }
    let root = machines_root(project_root);
    let dir = root.join(name);
    if !dir.join("state.json").is_file() {
        return Err(format!("machine '{}' tidak ditemukan", name));
    }
    std::fs::remove_dir_all(&dir).map_err(|e| format!("hapus '{}': {}", dir.display(), e))
}

pub fn set_machine_status(
    project_root: Option<&Path>,
    name: &str,
    running: bool,
) -> Result<(), String> {
    let root = machines_root(project_root);
    let mgr = Manager::new(&root);
    let status = if running {
        MachineStatus::Running
    } else {
        MachineStatus::Stopped
    };
    mgr.set_status(name, status).map(|_| ())
}

/// Nama berikutnya: `vm0`, `vm1`, ... (atau `<prefix>-clone`, `-clone2`, ...).
pub fn next_machine_name(existing: &[String], prefix: &str) -> String {
    if prefix == "vm" {
        for i in 0..10_000 {
            let cand = format!("vm{}", i);
            if !existing.iter().any(|n| n == &cand) {
                return cand;
            }
        }
        return "vm".to_string();
    }
    let base = format!("{}-clone", prefix);
    if !existing.iter().any(|n| n == &base) {
        return base;
    }
    for i in 2..10_000 {
        let cand = format!("{}-clone{}", prefix, i);
        if !existing.iter().any(|n| n == &cand) {
            return cand;
        }
    }
    format!("{}-clone", prefix)
}

// ───────────────────────── Hardware model (MHIR) ─────────────────────────

fn arch_from_cpu_name(name: &str) -> String {
    let n = name.to_ascii_lowercase();
    if n.contains("rv64") || n.contains("riscv64") || n.contains("c906") || n.contains("c910") {
        "riscv64".to_string()
    } else if n.contains("aarch64") || n.contains("arm64") || n.contains("arm") {
        "aarch64".to_string()
    } else if n.contains("x86") || n.contains("amd64") || n.contains("i386") {
        "x86_64".to_string()
    } else {
        "riscv32".to_string()
    }
}

fn build_hardware_model(
    design: Option<&IrDesign>,
    selected: Option<&VmMachineRow>,
) -> VmHardwareModel {
    let Some(design) = design else {
        return VmHardwareModel::default();
    };
    let mhir: MhirDesign = mhir::extract(design);
    let top = mhir.modules.first();

    let top_name = top
        .map(|m| m.name.as_str().to_string())
        .unwrap_or_else(|| mhir.top.as_str().to_string());
    let module_count = mhir.modules.len();
    let signal_count: usize = mhir.modules.iter().map(|m| m.signal_count).sum();

    // ── Devices (top dulu; fallback agregat unik semua module) ──
    let mut devices: Vec<VmDeviceRow> = Vec::new();
    let mut push_device = |mhir_dev: &mivon_vm::mhir::MhirDevice| {
        if devices.iter().any(|d| d.name == mhir_dev.name.as_str()) {
            return;
        }
        let mut base = mhir_dev.mmio.map(|r| r.base);
        let mut size = mhir_dev.mmio.map(|r| r.size);
        let mut irq = mhir_dev.irq;
        if let Some(sel) = selected {
            if let Some(ov) = sel
                .config_devices
                .iter()
                .find(|c| c.name == mhir_dev.name.as_str())
            {
                if ov.mmio.is_some() {
                    base = ov.mmio;
                }
                if ov.size.is_some() {
                    size = ov.size;
                }
                if ov.irq.is_some() {
                    irq = ov.irq;
                }
            }
        }
        devices.push(VmDeviceRow {
            name: mhir_dev.name.as_str().to_string(),
            module: mhir_dev.module.as_str().to_string(),
            kind: mhir_dev.kind.label().to_string(),
            base,
            size,
            irq,
            ports: mhir_dev
                .ports
                .iter()
                .map(|p| {
                    (
                        p.name.as_str().to_string(),
                        match p.direction {
                            PortDir::Input => "in".to_string(),
                            PortDir::Output => "out".to_string(),
                            PortDir::Inout => "inout".to_string(),
                        },
                        p.width,
                    )
                })
                .collect(),
            back: mhir_dev.back.display(),
            state: if base.is_some() {
                "mapped".to_string()
            } else {
                "unmapped".to_string()
            },
            source: if selected.is_some() {
                "MHIR + machine.toml".to_string()
            } else {
                "MHIR".to_string()
            },
        });
    };
    let mut had_top_devices = false;
    if let Some(t) = top {
        for d in &t.devices {
            had_top_devices = true;
            push_device(d);
        }
    }
    if !had_top_devices {
        for m in &mhir.modules {
            for d in &m.devices {
                push_device(d);
            }
        }
    }
    if let Some(sel) = selected {
        for c in &sel.config_devices {
            if c.name != "—" && !devices.iter().any(|d| d.name == c.name) {
                devices.push(VmDeviceRow {
                    name: c.name.clone(),
                    module: "config".to_string(),
                    kind: DeviceKind::from_module_name(&c.name).label().to_string(),
                    base: c.mmio,
                    size: c.size,
                    irq: c.irq,
                    ports: Vec::new(),
                    back: "-".to_string(),
                    state: if c.mmio.is_some() {
                        "mapped".to_string()
                    } else {
                        "unmapped".to_string()
                    },
                    source: "machine.toml [[devices]]".to_string(),
                });
            }
        }
    }

    // ── CPU model ──
    let cpu = devices.iter().find(|d| d.kind == "cpu").map(|d| {
        let arch = arch_from_cpu_name(&format!("{} {}", d.name, d.module));
        let width = if arch.contains("64") { 64 } else { 32 };
        VmCpuModel {
            name: d.name.clone(),
            module: d.module.clone(),
            isa: match arch.as_str() {
                "riscv32" => "rv32i".to_string(),
                "riscv64" => "rv64i".to_string(),
                other => other.to_string(),
            },
            arch,
            width,
            regs: 32,
            features: "—".to_string(),
            back: d.back.clone(),
        }
    });

    // ── Memories + address map ──
    let mut address_map: Vec<(String, u64, u64)> = mhir
        .address_map
        .iter()
        .map(|(n, r)| (n.as_str().to_string(), r.base, r.size))
        .collect();
    let mut memories: Vec<VmMemoryRow> = Vec::new();
    let mut push_memory = |m: &mivon_vm::mhir::MhirMemory| {
        if memories.iter().any(|x| x.name == m.name.as_str()) {
            return;
        }
        let base = address_map
            .iter()
            .find(|(n, _, _)| n == m.name.as_str())
            .map(|(_, b, _)| *b);
        let size = (m.elem_width.max(1) as u64 * m.depth as u64).div_ceil(8);
        let kind = match m.kind {
            MemoryKind::Ram => "RAM",
            MemoryKind::Rom => "ROM",
        };
        memories.push(VmMemoryRow {
            name: m.name.as_str().to_string(),
            kind: kind.to_string(),
            base,
            size: Some(size),
            elem_width: m.elem_width,
            depth: m.depth,
            source: "MHIR memory".to_string(),
            used: None,
            attr: if kind == "ROM" { "r-x" } else { "rw-" }.to_string(),
            back: m.back.display(),
        });
    };
    if let Some(t) = top {
        for m in &t.memories {
            push_memory(m);
        }
    }
    for m in &mhir.modules {
        for mem in &m.memories {
            push_memory(mem);
        }
    }

    // ── Clock/reset/register (top dulu, fallback agregat) ──
    let mut raw_clocks: Vec<(String, String, Option<String>)> = Vec::new();
    let mut raw_resets: Vec<(String, bool, bool)> = Vec::new();
    type RawReg = (String, usize, Option<String>, Option<String>, String);
    let mut raw_regs: Vec<RawReg> = Vec::new();
    let collect_module = |m: &mivon_vm::mhir::MhirModule,
                          clocks: &mut Vec<(String, String, Option<String>)>,
                          resets: &mut Vec<(String, bool, bool)>,
                          regs: &mut Vec<RawReg>| {
        for c in &m.clocks {
            let name = c.name.as_str().to_string();
            if !clocks.iter().any(|(n, _, _)| n == &name) {
                clocks.push((
                    name,
                    match c.edge {
                        mivon_vm::mhir::ClockEdgeKind::PosEdge => "posedge".to_string(),
                        mivon_vm::mhir::ClockEdgeKind::NegEdge => "negedge".to_string(),
                    },
                    c.hier.map(|h| h.as_str().to_string()),
                ));
            }
        }
        for r in &m.resets {
            let name = r.signal.as_str().to_string();
            if !resets.iter().any(|(n, _, _)| n == &name) {
                resets.push((name, r.polarity, r.async_));
            }
        }
        for reg in &m.registers {
            let name = reg.name.as_str().to_string();
            if !regs.iter().any(|(n, _, _, _, _)| n == &name) {
                regs.push((
                    name,
                    reg.width,
                    reg.clock.map(|c| c.as_str().to_string()),
                    reg.reset.map(|c| c.as_str().to_string()),
                    reg.back.display(),
                ));
            }
        }
    };
    if let Some(t) = top {
        collect_module(t, &mut raw_clocks, &mut raw_resets, &mut raw_regs);
    }
    if raw_clocks.is_empty() && raw_resets.is_empty() && raw_regs.is_empty() {
        for m in &mhir.modules {
            collect_module(m, &mut raw_clocks, &mut raw_resets, &mut raw_regs);
        }
    }
    let registers_total = raw_regs.len();
    let registers: Vec<VmRegisterRow> = raw_regs
        .iter()
        .take(600)
        .map(|(name, width, clock, reset, back)| VmRegisterRow {
            name: name.clone(),
            width: *width,
            clock: clock.clone(),
            reset: reset.clone(),
            back: back.clone(),
        })
        .collect();
    let clocks: Vec<VmClockRow> = raw_clocks
        .iter()
        .map(|(name, edge, hier)| {
            let affected = raw_regs
                .iter()
                .filter(|(_, _, c, _, _)| c.as_deref() == Some(name.as_str()))
                .count();
            VmClockRow {
                name: name.clone(),
                edge: edge.clone(),
                hier: hier.clone(),
                freq: "—".to_string(),
                period: "—".to_string(),
                source: "RTL port".to_string(),
                affected,
            }
        })
        .collect();
    let resets: Vec<VmResetRow> = raw_resets
        .iter()
        .map(|(signal, polarity, async_)| {
            let affected = raw_regs
                .iter()
                .filter(|(_, _, _, r, _)| r.as_deref() == Some(signal.as_str()))
                .count();
            VmResetRow {
                signal: signal.clone(),
                polarity: if *polarity {
                    "active-high".to_string()
                } else {
                    "active-low".to_string()
                },
                async_: *async_,
                asserted: "—".to_string(),
                affected,
            }
        })
        .collect();

    VmHardwareModel {
        has_design: true,
        top: top_name,
        source_file: mhir.source_file.clone(),
        module_count,
        signal_count,
        cpu,
        devices,
        memories,
        address_map: {
            address_map.sort_by_key(|(_, b, _)| *b);
            address_map
        },
        clocks,
        resets,
        registers,
        registers_total,
        mhir_text: mivon_vm::dump::dump_mhir(&mhir),
    }
}

// ───────────────────────── Memory regions ─────────────────────────

fn build_memory_rows(
    hardware: &VmHardwareModel,
    selected: Option<&VmMachineRow>,
) -> Vec<VmMemoryRow> {
    let mut rows: Vec<VmMemoryRow> = Vec::new();
    // Konfigurasi machine (bila ada) menang sebagai sumber region runtime.
    if let Some(sel) = selected {
        if let (Some(base), Some(size)) = (sel.ram_base, sel.ram_size) {
            rows.push(VmMemoryRow {
                name: "RAM".to_string(),
                kind: "RAM".to_string(),
                base: Some(base),
                size: Some(size),
                elem_width: 8,
                depth: size as usize,
                source: "machine.toml [memory]".to_string(),
                used: None,
                attr: "rw-".to_string(),
                back: "-".to_string(),
            });
        }
        if let Some(rom) = sel.rom_size {
            rows.push(VmMemoryRow {
                name: "ROM".to_string(),
                kind: "ROM".to_string(),
                base: Some(0),
                size: Some(rom),
                elem_width: 8,
                depth: rom as usize,
                source: "machine.toml [memory]".to_string(),
                used: None,
                attr: "r-x".to_string(),
                back: "-".to_string(),
            });
        }
    }
    // Memory dari MHIR.
    for m in &hardware.memories {
        if rows.iter().any(|r| r.name == m.name) {
            continue;
        }
        let mut row = m.clone();
        if let Some(base) = row.base {
            if let Some(sel) = selected {
                if sel.ram_base == Some(base) && row.kind == "RAM" {
                    // sudah terwakili region RAM dari config
                    continue;
                }
            }
        }
        row.attr = if row.kind == "ROM" { "r-x" } else { "rw-" }.to_string();
        rows.push(row);
    }
    // MMIO: address_map + device mmio.
    for (name, base, size) in &hardware.address_map {
        if rows
            .iter()
            .any(|r| r.name == *name || r.base == Some(*base))
        {
            continue;
        }
        rows.push(VmMemoryRow {
            name: name.clone(),
            kind: "MMIO".to_string(),
            base: Some(*base),
            size: Some(*size),
            elem_width: 8,
            depth: 0,
            source: "MHIR address_map".to_string(),
            used: None,
            attr: "rw-".to_string(),
            back: "-".to_string(),
        });
    }
    for d in &hardware.devices {
        if let (Some(base), Some(size)) = (d.base, d.size) {
            if rows.iter().any(|r| r.base == Some(base)) {
                continue;
            }
            rows.push(VmMemoryRow {
                name: d.name.clone(),
                kind: "MMIO".to_string(),
                base: Some(base),
                size: Some(size),
                elem_width: 8,
                depth: 0,
                source: "MHIR device".to_string(),
                used: None,
                attr: "rw-".to_string(),
                back: d.back.clone(),
            });
        }
    }
    rows.sort_by_key(|r| r.base.unwrap_or(u64::MAX));
    rows
}

// ───────────────────────── Snapshots ─────────────────────────

fn snapshot_meta_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("snapshot");
    path.with_file_name(format!("{}.json", name))
}

fn read_snapshot_meta(path: &Path) -> (Option<VmExecMode>, Option<u64>) {
    let meta_path = snapshot_meta_path(path);
    let Ok(text) = std::fs::read_to_string(&meta_path) else {
        return (None, None);
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return (None, None);
    };
    let mode = v.get("mode").and_then(|m| m.as_str()).map(|m| match m {
        "rtl-accurate" => VmExecMode::RtlAccurate,
        "fast" => VmExecMode::Fast,
        "debug" => VmExecMode::Debug,
        _ => VmExecMode::Functional,
    });
    let rev = v.get("hw_rev").and_then(|r| r.as_u64());
    (mode, rev)
}

pub fn list_snapshots(selected: Option<&VmMachineRow>) -> Vec<VmSnapshotRow> {
    let Some(sel) = selected else {
        return Vec::new();
    };
    let dir = sel.dir.join("snapshots");
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("json"))
            .unwrap_or(false)
        {
            continue;
        }
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("snapshot")
            .to_string();
        let name = file_name
            .strip_suffix(".mivsnap")
            .unwrap_or(&file_name)
            .to_string();
        let meta = std::fs::metadata(&path).ok();
        let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let created = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| fmt_epoch_hms(d.as_secs()))
            .unwrap_or_else(|| "—".to_string());
        let (mode, hw_rev) = read_snapshot_meta(&path);
        let (valid, steps, cycles, error, regions, devices) =
            match MachineSnapshot::load_file(&path) {
                Ok(snap) => (
                    true,
                    snap.steps,
                    snap.cycles,
                    None,
                    snap.regions
                        .iter()
                        .map(|r| (r.name.clone(), r.base, r.size, r.pages.len()))
                        .collect(),
                    snap.devices
                        .iter()
                        .map(|d| (d.name.clone(), d.base, d.size, d.state.len()))
                        .collect(),
                ),
                Err(e) => (false, 0, 0, Some(e), Vec::new(), Vec::new()),
            };
        rows.push(VmSnapshotRow {
            name,
            file_name,
            path,
            size_bytes,
            steps,
            cycles,
            created,
            mode,
            hw_rev,
            valid,
            error,
            regions,
            devices,
        });
    }
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    rows
}

pub fn save_snapshot(
    machine_dir: &Path,
    name: &str,
    snap: &MachineSnapshot,
    mode: VmExecMode,
    hw_rev: u64,
) -> Result<PathBuf, String> {
    let dir = machine_dir.join("snapshots");
    std::fs::create_dir_all(&dir).map_err(|e| format!("buat direktori snapshots: {}", e))?;
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let path = dir.join(format!("{}.mivsnap", safe));
    snap.save_file(&path)?;
    let meta = serde_json::json!({
        "mode": match mode {
            VmExecMode::RtlAccurate => "rtl-accurate",
            VmExecMode::Functional => "functional",
            VmExecMode::Fast => "fast",
            VmExecMode::Debug => "debug",
        },
        "hw_rev": hw_rev,
    });
    let _ = std::fs::write(snapshot_meta_path(&path), meta.to_string());
    Ok(path)
}

pub fn delete_snapshot(machine_dir: &Path, file_name: &str) -> Result<(), String> {
    if file_name.contains('/') || file_name.contains('\\') || file_name.contains("..") {
        return Err("nama snapshot tidak valid".into());
    }
    let path = machine_dir.join("snapshots").join(file_name);
    if !path.is_file() {
        return Err(format!("snapshot '{}' tidak ditemukan", file_name));
    }
    std::fs::remove_file(&path).map_err(|e| format!("hapus snapshot: {}", e))?;
    let _ = std::fs::remove_file(snapshot_meta_path(&path));
    Ok(())
}

// ───────────────────────── Boot images ─────────────────────────

fn scan_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>, limit: usize) {
    if depth > 4 || out.len() >= limit {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if out.len() >= limit {
            break;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if path.is_dir() {
            if matches!(
                name.as_str(),
                "target" | ".git" | ".mivon" | "node_modules" | "build" | "out"
            ) {
                continue;
            }
            scan_files(&path, depth + 1, out, limit);
        } else {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(ext.as_str(), "elf" | "bin" | "iso") {
                out.push(path);
            }
        }
    }
}

fn boot_row_from_path(path: &Path, source: &str, ram_base: Option<u64>) -> VmBootImageRow {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("boot")
        .to_string();
    let mut row = VmBootImageRow {
        name,
        path: path.to_path_buf(),
        source: source.to_string(),
        ..Default::default()
    };
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => {
            row.error = Some(format!("tidak ditemukan: {}", e));
            return row;
        }
    };
    row.size = meta.len();
    if row.size > 64 * 1024 * 1024 {
        row.kind = "large".to_string();
        row.valid = true;
        row.error = Some("file > 64 MiB — isi tidak dibaca untuk checksum".to_string());
        return row;
    }
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            row.error = Some(format!("baca gagal: {}", e));
            return row;
        }
    };
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if bytes.starts_with(b"\x7fELF") {
        match parse_elf(&bytes) {
            Ok((hdr, _)) => {
                row.kind = if hdr.class == 2 { "ELF64" } else { "ELF32" }.to_string();
                row.entry = Some(hdr.entry);
                row.load_addr = Some(ram_base.unwrap_or(0));
                row.valid = true;
            }
            Err(e) => {
                row.kind = "ELF?".to_string();
                row.error = Some(e);
            }
        }
    } else if ext == "iso" || bytes.get(0x8001) == Some(&b'C') && bytes.get(0x8002) == Some(&b'D') {
        row.kind = "ISO".to_string();
        row.valid = true;
        row.load_addr = Some(ram_base.unwrap_or(0));
        row.error = Some("boot ISO belum didukung runtime GUI (hanya ELF/raw .bin)".to_string());
    } else if ext == "bin" {
        row.kind = "raw".to_string();
        row.valid = true;
        row.entry = ram_base;
        row.load_addr = ram_base;
    } else {
        row.kind = "unknown".to_string();
        row.valid = false;
        row.error = Some("format boot tidak dikenali (bukan ELF/raw .bin/ISO)".to_string());
    }
    let sum: u64 = bytes
        .iter()
        .fold(0u64, |acc, b| acc.wrapping_add(*b as u64));
    row.checksum = Some(format!("0x{:08x}", sum));
    row
}

fn build_boot_images(
    project_root: Option<&Path>,
    selected: Option<&VmMachineRow>,
) -> Vec<VmBootImageRow> {
    let mut rows: Vec<VmBootImageRow> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let ram_base = selected.and_then(|s| s.ram_base);
    let mut push = |path: PathBuf, source: &str, rows: &mut Vec<VmBootImageRow>| {
        let key = path.to_string_lossy().to_string();
        if seen.contains(&key) {
            return;
        }
        seen.push(key);
        rows.push(boot_row_from_path(&path, source, ram_base));
    };

    if let Some(sel) = selected {
        if let Some(fw) = &sel.firmware {
            let p = PathBuf::from(fw);
            let cand = if p.is_absolute() {
                p
            } else if sel.dir.join(&p).exists() {
                sel.dir.join(&p)
            } else if let Some(root) = project_root {
                root.join(&p)
            } else {
                sel.dir.join(&p)
            };
            push(cand, "config firmware", &mut rows);
        }
        if let Some(iso) = &sel.iso {
            let p = PathBuf::from(iso);
            let cand = if p.is_absolute() {
                p
            } else if sel.dir.join(&p).exists() {
                sel.dir.join(&p)
            } else if let Some(root) = project_root {
                root.join(&p)
            } else {
                sel.dir.join(&p)
            };
            push(cand, "config iso", &mut rows);
        }
    }
    if let Some(root) = project_root {
        let mut found = Vec::new();
        scan_files(root, 0, &mut found, 24);
        for p in found {
            push(p, "project scan", &mut rows);
        }
    }
    if let Some(sel) = selected {
        let mut found = Vec::new();
        scan_files(&sel.dir, 0, &mut found, 8);
        for p in found {
            push(p, "machine dir", &mut rows);
        }
    }
    rows
}

// ───────────────────────── Device tree ─────────────────────────

fn build_tree(hardware: &VmHardwareModel, selected: Option<&VmMachineRow>) -> Option<VmTreeNode> {
    if !hardware.has_design && selected.is_none() {
        return None;
    }
    let ram = selected
        .and_then(|s| s.ram_base.zip(s.ram_size))
        .or_else(|| {
            hardware
                .memories
                .iter()
                .find(|m| m.kind == "RAM")
                .and_then(|m| m.base.zip(m.size))
        });
    let arch = selected
        .map(|s| s.architecture.clone())
        .or_else(|| hardware.cpu.as_ref().map(|c| c.arch.clone()))
        .unwrap_or_else(|| "riscv32".to_string());
    let clock_names: Vec<String> = hardware.clocks.iter().map(|c| c.name.clone()).collect();

    let mut root = VmTreeNode {
        path: "/".to_string(),
        name: "/".to_string(),
        depth: 0,
        compatible: Some(format!(
            "mivon,{}",
            if hardware.top.is_empty() {
                "hardware"
            } else {
                &hardware.top
            }
        )),
        status: "okay".to_string(),
        ..Default::default()
    };

    let mut cpus = VmTreeNode {
        path: "/cpus".to_string(),
        name: "cpus".to_string(),
        depth: 1,
        compatible: Some("simple-bus".to_string()),
        status: "okay".to_string(),
        ..Default::default()
    };
    let cpu_node = VmTreeNode {
        path: "/cpus/cpu@0".to_string(),
        name: "cpu@0".to_string(),
        depth: 2,
        compatible: Some(if arch.contains("riscv") {
            "riscv".to_string()
        } else {
            arch.clone()
        }),
        reg: Some((0, 0)),
        clocks: clock_names.iter().take(1).cloned().collect(),
        status: if hardware.cpu.is_some() {
            "okay".to_string()
        } else {
            "unavailable".to_string()
        },
        device_type: Some("cpu".to_string()),
        ..Default::default()
    };
    cpus.children.push(cpu_node);
    root.children.push(cpus);

    if let Some((base, size)) = ram {
        root.children.push(VmTreeNode {
            path: format!("/memory@{:x}", base),
            name: format!("memory@{:x}", base),
            depth: 1,
            compatible: Some("mivon,memory".to_string()),
            reg: Some((base, size)),
            status: "okay".to_string(),
            device_type: Some("memory".to_string()),
            ..Default::default()
        });
    } else {
        root.children.push(VmTreeNode {
            path: "/memory".to_string(),
            name: "memory".to_string(),
            depth: 1,
            status: "disabled".to_string(),
            device_type: Some("memory".to_string()),
            ..Default::default()
        });
    }

    let mut soc = VmTreeNode {
        path: "/soc".to_string(),
        name: "soc".to_string(),
        depth: 1,
        compatible: Some("simple-bus".to_string()),
        status: "okay".to_string(),
        ..Default::default()
    };
    for d in &hardware.devices {
        if d.kind == "cpu" {
            continue;
        }
        let node_name = match d.base {
            Some(base) => format!("{}@{:x}", d.kind, base),
            None => d.kind.clone(),
        };
        let compatible = match d.kind.as_str() {
            "uart" => Some("ns16550a".to_string()),
            "timer" => Some("riscv,timer".to_string()),
            "plic" | "interrupt-controller" => Some("sifive,plic-1.0.0".to_string()),
            "clint" => Some("sifive,clint0".to_string()),
            "virtio" => Some("virtio,mmio".to_string()),
            "gpio" => Some("mivon,gpio".to_string()),
            "spi" => Some("mivon,spi".to_string()),
            "i2c" => Some("mivon,i2c".to_string()),
            "storage" => Some("mivon,storage".to_string()),
            "network" => Some("mivon,network".to_string()),
            _ => Some(format!("mivon,{}", d.module)),
        };
        soc.children.push(VmTreeNode {
            path: format!("/soc/{}", node_name),
            name: node_name,
            depth: 2,
            compatible,
            reg: d.base.zip(d.size.or(Some(0x1000))),
            interrupts: d.irq,
            clocks: clock_names.iter().take(1).cloned().collect(),
            status: if d.base.is_some() {
                "okay".to_string()
            } else {
                "disabled".to_string()
            },
            ..Default::default()
        });
    }
    root.children.push(soc);

    root.children.push(VmTreeNode {
        path: "/chosen".to_string(),
        name: "chosen".to_string(),
        depth: 1,
        compatible: None,
        status: "okay".to_string(),
        ..Default::default()
    });

    Some(root)
}

fn tree_find<'a>(node: &'a VmTreeNode, path: &str) -> Option<&'a VmTreeNode> {
    if node.path == path {
        return Some(node);
    }
    for c in &node.children {
        if let Some(f) = tree_find(c, path) {
            return Some(f);
        }
    }
    None
}

pub fn tree_node<'a>(data: &'a VmData, path: &str) -> Option<&'a VmTreeNode> {
    data.tree.as_ref().and_then(|t| tree_find(t, path))
}

pub fn flatten_tree(
    node: &VmTreeNode,
    collapsed: &std::collections::HashSet<String>,
    out: &mut Vec<VmTreeNode>,
    limit: usize,
) {
    if out.len() >= limit {
        return;
    }
    out.push(node.clone());
    if collapsed.contains(&node.path) {
        return;
    }
    for child in &node.children {
        flatten_tree(child, collapsed, out, limit);
    }
}

pub fn dts_text(root: &VmTreeNode) -> String {
    fn write_node(node: &VmTreeNode, indent: usize, out: &mut String) {
        let pad = "  ".repeat(indent);
        let name = if node.name == "/" {
            ""
        } else {
            node.name.as_str()
        };
        out.push_str(&format!("{}{} {{\n", pad, name));
        let ipad = "  ".repeat(indent + 1);
        if let Some(c) = &node.compatible {
            out.push_str(&format!("{}compatible = \"{}\";\n", ipad, c));
        }
        if let Some(t) = &node.device_type {
            out.push_str(&format!("{}device_type = \"{}\";\n", ipad, t));
        }
        if let Some((base, size)) = node.reg {
            out.push_str(&format!("{}reg = <0x{:x} 0x{:x}>;\n", ipad, base, size));
        }
        if let Some(irq) = node.interrupts {
            out.push_str(&format!("{}interrupts = <{}>;\n", ipad, irq));
        }
        if !node.clocks.is_empty() {
            out.push_str(&format!(
                "{}clocks = <&{}>;\n",
                ipad,
                node.clocks.join(">, <&")
            ));
        }
        out.push_str(&format!("{}status = \"{}\";\n", ipad, node.status));
        for c in &node.children {
            write_node(c, indent + 1, out);
        }
        out.push_str(&format!("{}}};\n", pad));
    }
    let mut out = String::new();
    write_node(root, 0, &mut out);
    out
}

fn fdt_add_node(b: &mut FdtBuilder, node: &VmTreeNode) {
    let name = if node.name == "/" {
        ""
    } else {
        node.name.as_str()
    };
    b.begin_node(name);
    if node.name == "/" {
        b.prop_u32("#address-cells", 2);
        b.prop_u32("#size-cells", 2);
    }
    if let Some(c) = &node.compatible {
        b.prop_string("compatible", c);
    }
    if let Some(t) = &node.device_type {
        b.prop_string("device_type", t);
    }
    if let Some((base, size)) = node.reg {
        b.prop_u32_array(
            "reg",
            &[
                (base >> 32) as u32,
                base as u32,
                (size >> 32) as u32,
                size as u32,
            ],
        );
    }
    if let Some(irq) = node.interrupts {
        b.prop_u32("interrupts", irq);
    }
    if !node.clocks.is_empty() {
        b.prop_string("clock-names", &node.clocks.join(","));
    }
    b.prop_string("status", &node.status);
    for c in &node.children {
        fdt_add_node(b, c);
    }
    b.end_node();
}

pub fn export_dtb(state: &GuiState) -> Result<PathBuf, String> {
    let Some(tree) = &state.vm_data.tree else {
        return Err("Belum ada device tree — compile/elaborate dulu".into());
    };
    let mut b = FdtBuilder::new();
    fdt_add_node(&mut b, tree);
    let bytes = b.finish();
    let dest = state
        .project_root
        .clone()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("device-tree.dtb");
    std::fs::write(&dest, bytes).map_err(|e| format!("tulis '{}': {}", dest.display(), e))?;
    Ok(dest)
}

// ───────────────────────── Runtime VM ─────────────────────────

/// Runtime VM nyata: interpreter `Machine` (RV32/RV64) + memori + transaksi.
pub struct VmRuntime {
    pub machine_name: String,
    pub machine_dir: PathBuf,
    pub machine: Machine,
    pub arch: String,
    pub isa: String,
    pub mode_config: VmExecMode,
    pub mode_effective: VmExecMode,
    pub boot_path: Option<PathBuf>,
    pub boot_kind: String,
    pub entry: u64,
    pub ram_base: u64,
    pub ram_size: u64,
    pub state: VmRunState,
    pub pc: u64,
    pub regs: [u64; 32],
    pub cycles: u64,
    pub instructions: u64,
    pub interrupts: u32,
    pub halted: bool,
    pub halt_reason: Option<String>,
    pub console: String,
    pub events: Vec<String>,
    pub last_error: Option<String>,
    pub max_chunk: u64,
    pub breakpoint_hit: Option<u64>,
    /// Info device MMIO runtime (UART/CLINT/PLIC/block) terakhir.
    pub runtime_devices: Vec<vm_devices::VmDeviceRuntime>,
}

impl VmRuntime {
    pub fn build(
        machine_dir: &Path,
        machine_name: &str,
        boot_path: Option<&Path>,
        mode_config: VmExecMode,
    ) -> Result<Self, String> {
        let cfg_path = machine_dir.join("machine.toml");
        let cfg = EmuConfig::load_file(&cfg_path)?;
        let resolved = cfg.resolve()?;
        let arch = resolved
            .architecture
            .clone()
            .or_else(|| resolved.cpu.clone())
            .unwrap_or_else(|| "riscv32".to_string());
        let (ram_base, ram_size) =
            match (resolved.ram_base, resolved.ram_size) {
                (Some(base), Some(size)) if size > 0 => (base, size),
                _ => return Err(
                    "machine tidak punya RAM — tambahkan [memory] ram = \"...\" di machine.toml"
                        .into(),
                ),
            };
        let use_mmap = ram_size > 16 * 1024 * 1024;
        let mut mem = MemoryMap::new();
        mem.add(RamRegion::new(
            Symbol::intern("ram"),
            ram_base,
            ram_size,
            RegionKind::Ram,
            use_mmap,
        )?)
        .map_err(|e| format!("memory map: {}", e))?;

        let Some(boot) = boot_path else {
            return Err(
                "Tidak ada boot image — letakkan file .elf/.bin di project atau set firmware di machine.toml".into(),
            );
        };
        let bytes =
            std::fs::read(boot).map_err(|e| format!("baca boot '{}': {}", boot.display(), e))?;
        let (cpu, entry, boot_kind): (Box<dyn CpuCore>, u64, String) =
            if bytes.starts_with(b"\x7fELF") {
                let (hdr, _) = parse_elf(&bytes)?;
                let entry = load_elf(&bytes, &mut mem)?;
                let mut cpu: Box<dyn CpuCore> = if hdr.class == 2 {
                    Box::new(Rv64Cpu::new())
                } else {
                    Box::new(Rv32Cpu::new())
                };
                cpu.set_pc(entry);
                (
                    cpu,
                    entry,
                    if hdr.class == 2 { "ELF64" } else { "ELF32" }.to_string(),
                )
            } else {
                if bytes.len() as u64 > ram_size {
                    return Err(format!(
                        "raw image {} byte > RAM {} byte",
                        bytes.len(),
                        ram_size
                    ));
                }
                mem.load_bytes(ram_base, &bytes)
                    .map_err(|e| format!("load raw image: {}", e))?;
                let mut cpu: Box<dyn CpuCore> = if arch.contains("64") {
                    Box::new(Rv64Cpu::new())
                } else {
                    Box::new(Rv32Cpu::new())
                };
                cpu.set_pc(ram_base);
                (cpu, ram_base, "raw".to_string())
            };

        // Device MMIO standar RISC-V (UART/CLINT/PLIC/block) — hanya untuk
        // arsitektur RISC-V; x86 memakai port I/O internal CPU.
        let arch_lc = arch.to_ascii_lowercase();
        let arch_is_riscv = arch_lc.starts_with("riscv") || arch_lc == "rv32" || arch_lc == "rv64";
        if arch_is_riscv {
            let storage_rel = cfg
                .storage
                .as_ref()
                .and_then(|s| s.image.clone())
                .or_else(|| cfg.block.first().cloned());
            let storage_path = storage_rel.map(|s| {
                let p = PathBuf::from(&s);
                if p.is_absolute() || p.exists() {
                    p
                } else if machine_dir.join(&p).exists() {
                    machine_dir.join(&p)
                } else {
                    p
                }
            });
            vm_devices::attach_standard_devices(&mut mem, storage_path.as_deref())?;
        }
        mem.enable_transaction_recording();
        let machine = Machine::new(cpu, mem, 0);
        let mut rt = Self {
            machine_name: machine_name.to_string(),
            machine_dir: machine_dir.to_path_buf(),
            machine,
            arch: arch.clone(),
            isa: if arch.contains("64") {
                "rv64i"
            } else {
                "rv32i"
            }
            .to_string(),
            mode_config,
            mode_effective: VmExecMode::effective_runtime(mode_config),
            boot_path: Some(boot.to_path_buf()),
            boot_kind,
            entry,
            ram_base,
            ram_size,
            state: VmRunState::Stopped,
            pc: entry,
            regs: [0; 32],
            cycles: 0,
            instructions: 0,
            interrupts: 0,
            halted: false,
            halt_reason: None,
            console: String::new(),
            events: Vec::new(),
            last_error: None,
            max_chunk: 2000,
            breakpoint_hit: None,
            runtime_devices: Vec::new(),
        };
        rt.refresh_devices();
        rt.sync_regs();
        if !rt.runtime_devices.is_empty() {
            let names = rt
                .runtime_devices
                .iter()
                .map(|d| format!("{}@{}", d.name, hex_addr(d.base)))
                .collect::<Vec<_>>()
                .join(", ");
            rt.events.push(format!("0 cyc  device MMIO: {}", names));
        }
        rt.events.push(format!(
            "0 cyc  boot {} ({}) dimuat @ 0x{:08x}",
            boot.display(),
            rt.boot_kind,
            entry
        ));
        Ok(rt)
    }

    fn refresh_devices(&mut self) {
        self.runtime_devices = vm_devices::collect_runtime_devices(&self.machine.mem);
    }

    fn sync_regs(&mut self) {
        self.pc = self.machine.cpu.pc();
        for i in 0..32 {
            self.regs[i] = self.machine.cpu.read_reg(i);
        }
    }

    fn apply_result(&mut self, res: MachineResult) {
        self.pc = res.pc;
        self.cycles = res.cycles;
        self.instructions = res.steps;
        if !res.console.is_empty() || !res.serial.is_empty() {
            let mut out = String::new();
            format_console_bytes(&mut out, res.console.iter().chain(res.serial.iter()));
            self.console = out;
        }
        // Output device MMIO (UART 16550) bersifat inkremental — append.
        let dev_out = self.machine.mem.take_device_output();
        if !dev_out.is_empty() {
            let mut text = String::new();
            format_console_bytes(&mut text, dev_out.iter());
            append_console(&mut self.console, &text);
        }
        let mut irq = self.machine.irq_events();
        if res.halted {
            self.halted = true;
            self.halt_reason = Some(res.summary_without_console());
            self.state = VmRunState::Halted;
            if res.cause & 0x8000_0000 != 0 {
                irq = irq.saturating_add(1);
            }
        }
        if irq > 0 {
            self.interrupts = irq.min(u32::MAX as u64) as u32;
        }
        self.refresh_devices();
        self.sync_regs();
    }

    fn breakpoint_at(pc: u64, breakpoints: &[String]) -> Option<String> {
        for bp in breakpoints {
            let t = bp.trim().to_ascii_lowercase();
            let num = t
                .strip_prefix("0x")
                .or_else(|| t.strip_prefix("pc="))
                .unwrap_or(&t);
            let num = num.trim_start_matches("0x");
            if let Ok(v) = u64::from_str_radix(num, 16) {
                if v == pc {
                    return Some(bp.clone());
                }
            }
        }
        None
    }

    fn push_event(&mut self, msg: String) {
        self.events.push(msg);
        if self.events.len() > 300 {
            let drop = self.events.len() - 300;
            self.events.drain(0..drop);
        }
    }

    /// Jalankan sampai `steps` instruksi (berhenti bila halt/breakpoint).
    pub fn run_chunk(&mut self, steps: u64, breakpoints: &[String]) -> Result<(), String> {
        if self.halted {
            return Err("VM halted — Reset untuk menjalankan ulang".into());
        }
        self.last_error = None;
        self.breakpoint_hit = None;
        let mut done = 0u64;
        while done < steps {
            if let Some(bp) = Self::breakpoint_at(self.machine.cpu.pc(), breakpoints) {
                self.breakpoint_hit = Some(self.machine.cpu.pc());
                self.state = VmRunState::Paused;
                self.push_event(format!(
                    "{} cyc  breakpoint {} @ 0x{:08x}",
                    self.cycles,
                    bp,
                    self.machine.cpu.pc()
                ));
                return Ok(());
            }
            self.machine.max_steps = 1;
            match self.machine.run() {
                Ok(res) => {
                    done += 1;
                    let halted = res.halted;
                    self.apply_result(res);
                    if halted {
                        break;
                    }
                }
                Err(fault) => {
                    self.last_error = Some(fault.to_string());
                    self.push_event(format!("{} cyc  fault {}", self.cycles, fault));
                    self.state = VmRunState::Halted;
                    self.halted = true;
                    return Err(fault.to_string());
                }
            }
        }
        if !self.halted {
            self.state = VmRunState::Running;
        }
        self.push_event(format!(
            "{} instr / {} cyc  pc 0x{:08x}{}",
            self.instructions,
            self.cycles,
            self.pc,
            if self.halted { " · halted" } else { "" }
        ));
        Ok(())
    }

    pub fn start(&mut self, breakpoints: &[String], steps: u64) -> Result<(), String> {
        let res = self.run_chunk(steps, breakpoints);
        if res.is_ok() && self.state == VmRunState::Running {
            // tetap running (menunggu Start/Pause berikutnya)
        }
        res
    }

    pub fn step(&mut self, breakpoints: &[String]) -> Result<(), String> {
        if self.halted {
            return Err("VM halted — Reset untuk menjalankan ulang".into());
        }
        let res = self.run_chunk(1, breakpoints);
        if self.state == VmRunState::Running {
            self.state = VmRunState::Paused;
        }
        res
    }

    pub fn pause(&mut self) {
        if self.state == VmRunState::Running {
            self.state = VmRunState::Paused;
            self.push_event(format!("{} cyc  paused @ 0x{:08x}", self.cycles, self.pc));
        }
    }

    pub fn reset(&mut self) -> Result<(), String> {
        let fresh = Self::build(
            &self.machine_dir,
            &self.machine_name,
            self.boot_path.as_deref(),
            self.mode_config,
        )?;
        let events = std::mem::take(&mut self.events);
        *self = fresh;
        self.events = events;
        self.push_event("reset — CPU + memori dikembalikan ke boot awal".to_string());
        Ok(())
    }

    pub fn snapshot(&self) -> Result<MachineSnapshot, String> {
        if self.ram_size > 64 * 1024 * 1024 {
            return Err(format!(
                "snapshot GUI dibatasi RAM ≤ 64 MiB (RAM mesin {} = {})",
                self.machine_name,
                fmt_size(self.ram_size)
            ));
        }
        self.machine.snapshot()
    }

    pub fn restore(&mut self, snap: &MachineSnapshot) -> Result<(), String> {
        self.machine.restore(snap)?;
        self.cycles = snap.cycles;
        self.instructions = snap.steps;
        self.halted = false;
        self.halt_reason = None;
        self.state = VmRunState::Paused;
        self.refresh_devices();
        self.sync_regs();
        self.push_event(format!(
            "restore snapshot — {} instr / {} cyc @ 0x{:08x} ({} device MMIO)",
            snap.steps,
            snap.cycles,
            self.pc,
            snap.devices.len()
        ));
        Ok(())
    }

    pub fn transactions(&self) -> Vec<BusTransaction> {
        self.machine
            .mem
            .transaction_log
            .as_ref()
            .map(|log| log.borrow().transactions.clone())
            .unwrap_or_default()
    }

    pub fn region_bytes(&self, base: u64, size: u64) -> Option<&[u8]> {
        self.machine
            .mem
            .regions
            .iter()
            .find(|r| r.base == base && (size == 0 || r.size == size))
            .map(|r| r.bytes())
    }

    pub fn read_bytes(&self, addr: u64, len: usize) -> Option<&[u8]> {
        let region = self.machine.mem.region_at(addr)?;
        let off = (addr - region.base) as usize;
        let bytes = region.bytes();
        let end = off.checked_add(len)?;
        if end <= bytes.len() {
            Some(&bytes[off..end])
        } else {
            None
        }
    }

    pub fn region_at(&self, addr: u64) -> Option<String> {
        if let Some(idx) = self.machine.mem.mmio_index(addr) {
            return Some(self.machine.mem.mmio[idx].name.as_str().to_string());
        }
        self.machine
            .mem
            .region_at(addr)
            .map(|r| r.name.as_str().to_string())
    }

    pub fn used_bytes(&self, base: u64, size: u64) -> Option<u64> {
        if size > 16 * 1024 * 1024 {
            return None;
        }
        let bytes = self.region_bytes(base, size)?;
        Some(bytes.iter().filter(|b| **b != 0).count() as u64)
    }

    pub fn hex_dump(&self, addr: u64, rows: usize) -> Vec<String> {
        let mut out = Vec::new();
        for row in 0..rows.min(32) {
            let row_addr = addr.wrapping_add((row * 16) as u64);
            let Some(bytes) = self.read_bytes(row_addr, 16) else {
                break;
            };
            let hex: String = bytes
                .iter()
                .map(|b| format!("{:02x}", b))
                .collect::<Vec<_>>()
                .join(" ");
            let ascii: String = bytes
                .iter()
                .map(|b| {
                    if (32..=126).contains(b) {
                        *b as char
                    } else {
                        '.'
                    }
                })
                .collect();
            out.push(format!("{:08x}: {:<47}  {}", row_addr, hex, ascii));
        }
        out
    }
}

// ───────────────────────── Build VmData ─────────────────────────

pub fn vm_data(state: &GuiState) -> VmData {
    let manager_root = machines_root(state.project_root.as_deref());
    let machines_res = list_machines(state.project_root.as_deref());
    let (machines, error) = match machines_res {
        Ok(m) => (m, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let selected = state
        .vm_selected
        .as_ref()
        .and_then(|name| machines.iter().find(|m| &m.name == name).cloned())
        .or_else(|| machines.first().cloned());
    let mut hardware = build_hardware_model(state.design.as_ref(), selected.as_ref());
    // Isi frekuensi/periode clock dari analisis clock-reset bila tersedia.
    let cri = &state.clock_reset_info;
    if !cri.clocks.is_empty() {
        for hc in &mut hardware.clocks {
            if let Some(ci) = cri.clocks.iter().find(|c| c.name == hc.name) {
                hc.freq = format!("{:.3} MHz", ci.frequency_mhz);
                hc.period = format!("{:.3} ns", ci.period_ns);
            }
        }
    }
    let snapshots = list_snapshots(selected.as_ref());
    let boot_images = build_boot_images(state.project_root.as_deref(), selected.as_ref());
    let tree = build_tree(&hardware, selected.as_ref());
    let mut data = VmData {
        hardware,
        machines,
        selected,
        snapshots,
        boot_images,
        tree,
        manager_root,
        error,
    };

    // Isi `used` region dari runtime aktif (bila mesinnya sama dengan selected).
    let active_rt = state.vm_runtime.as_deref().filter(|rt| {
        data.selected
            .as_ref()
            .map(|s| s.name == rt.machine_name)
            .unwrap_or(false)
    });
    if let Some(rt) = active_rt {
        let mut rows = build_memory_rows(&data.hardware, data.selected.as_ref());
        for r in &mut rows {
            if let (Some(base), Some(size)) = (r.base, r.size) {
                if r.kind != "MMIO" {
                    r.used = rt.used_bytes(base, size);
                }
            }
        }
        data.hardware.memories = rows;
    }
    data
}

/// Baris memory dengan `used` dari runtime (state lengkap).
pub fn memory_rows_with_runtime(state: &GuiState) -> Vec<VmMemoryRow> {
    let mut rows = build_memory_rows(&state.vm_data.hardware, state.vm_data.selected.as_ref());
    if let Some(rt) = state.vm_active_runtime() {
        for r in &mut rows {
            if let (Some(base), Some(size)) = (r.base, r.size) {
                if r.kind != "MMIO" {
                    r.used = rt.used_bytes(base, size);
                }
            }
        }
    }
    rows
}

// ───────────────────────── Console helper ─────────────────────────

fn format_console_bytes<'a>(out: &mut String, bytes: impl Iterator<Item = &'a u8>) {
    for b in bytes {
        if *b == b'\n' || *b == b'\r' || *b == b'\t' || (32..=126).contains(b) {
            out.push(*b as char);
        } else {
            out.push_str(&format!("\\x{:02x}", b));
        }
    }
}

fn append_console(console: &mut String, text: &str) {
    const MAX_CONSOLE_CHARS: usize = 64 * 1024;
    console.push_str(text);
    if console.len() > MAX_CONSOLE_CHARS {
        let mut cut = console.len() - MAX_CONSOLE_CHARS;
        while cut < console.len() && !console.is_char_boundary(cut) {
            cut += 1;
        }
        console.drain(0..cut);
    }
}

// ───────────────────────── Reports ─────────────────────────

pub fn build_report(state: &GuiState) -> String {
    let data = &state.vm_data;
    let mut out = String::new();
    out.push_str("MIVON VM REPORT\n");
    out.push_str(&format!("project: {}\n", state.project_name));
    out.push_str(&format!("manager_root: {}\n", data.manager_root.display()));
    if let Some(sel) = &data.selected {
        out.push_str(&format!("machine: {}\n", sel.name));
        out.push_str(&format!(
            "architecture: {} · profile: {}\n",
            sel.architecture, sel.profile
        ));
        out.push_str(&format!(
            "mode_configured: {} · mode_effective: {}\n",
            sel.mode_config.badge(),
            sel.mode_effective.badge()
        ));
        out.push_str(&format!("accuracy: {}\n", sel.mode_effective.accuracy()));
        out.push_str(&format!(
            "ram: {}\n",
            match (sel.ram_base, sel.ram_size) {
                (Some(b), Some(s)) => format!("{} @ {}", fmt_size(s), hex_addr(b)),
                _ => "—".to_string(),
            }
        ));
        out.push_str(&format!("snapshots: {}\n", data.snapshots.len()));
    } else {
        out.push_str("machine: —\n");
    }
    if let Some(rt) = state.vm_active_runtime() {
        out.push_str(&format!("runtime_state: {}\n", rt.state.label()));
        out.push_str(&format!("cycles: {}\n", rt.cycles));
        out.push_str(&format!("instructions: {}\n", rt.instructions));
        out.push_str(&format!("interrupts: {}\n", rt.interrupts));
        out.push_str(&format!("pc: {}\n", hex_addr(rt.pc)));
        out.push_str(&format!("isa: {}\n", rt.isa));
        out.push_str(&format!(
            "boot: {}\n",
            match &rt.boot_path {
                Some(p) => format!("{} ({})", p.display(), rt.boot_kind),
                None => "—".to_string(),
            }
        ));
        out.push_str(&format!("halted: {}\n", rt.halted));
        if let Some(reason) = &rt.halt_reason {
            out.push_str(&format!("halt_reason: {}\n", reason));
        }
        if !rt.console.is_empty() {
            out.push_str("console:\n");
            for line in rt.console.lines().take(40) {
                out.push_str(&format!("  {}\n", line));
            }
        }
        if let Some(e) = &rt.last_error {
            out.push_str(&format!("error: {}\n", e));
        }
        if !rt.runtime_devices.is_empty() {
            out.push_str("\n[runtime_devices]\n");
            for d in &rt.runtime_devices {
                out.push_str(&format!(
                    "{}: {} @ {} · state={} · irq={:?} pending={} · r/w={}/{} · {}\n",
                    d.name,
                    d.kind,
                    hex_addr(d.base),
                    d.state,
                    d.irq,
                    d.irq_pending,
                    d.reads,
                    d.writes,
                    d.detail
                ));
            }
        }
    } else {
        out.push_str("runtime_state: not started\n");
    }
    if let Some(err) = &data.error {
        out.push_str(&format!("manager_error: {}\n", err));
    }
    out.push_str("\n[hardware_model]\n");
    out.push_str(&format!("top: {}\n", data.hardware.top));
    out.push_str(&format!(
        "cpu: {}\n",
        data.hardware
            .cpu
            .as_ref()
            .map(|c| format!("{} ({})", c.name, c.isa))
            .unwrap_or_else(|| "—".to_string())
    ));
    out.push_str(&format!(
        "devices: {}\n",
        data.hardware
            .devices
            .iter()
            .map(|d| d.name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    ));
    out.push_str(&format!(
        "clocks: {}\n",
        data.hardware
            .clocks
            .iter()
            .map(|c| c.name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    ));
    out.push_str(&format!(
        "resets: {}\n",
        data.hardware
            .resets
            .iter()
            .map(|r| r.signal.clone())
            .collect::<Vec<_>>()
            .join(", ")
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fmt_size_units() {
        assert_eq!(fmt_size(0), "0 B");
        assert_eq!(fmt_size(512), "512 B");
        assert_eq!(fmt_size(2048), "2 KiB");
        assert_eq!(fmt_size(16 * 1024 * 1024), "16.0 MiB");
        assert_eq!(fmt_size(2 * 1024 * 1024 * 1024), "2.0 GiB");
    }

    #[test]
    fn hex_addr_is_padded() {
        assert_eq!(hex_addr(0x8000_0000), "0x80000000");
        assert_eq!(hex_addr(0x100), "0x00000100");
    }

    #[test]
    fn next_machine_name_sequence() {
        let existing = vec!["vm0".to_string(), "vm1".to_string()];
        assert_eq!(next_machine_name(&existing, "vm"), "vm2");
        assert_eq!(next_machine_name(&[], "vm"), "vm0");
        let clones = vec!["soc-clone".to_string()];
        assert_eq!(next_machine_name(&clones, "soc"), "soc-clone2");
        assert_eq!(next_machine_name(&[], "soc"), "soc-clone");
    }

    #[test]
    fn runtime_mode_never_claims_rtl_accurate() {
        assert_eq!(
            VmExecMode::effective_runtime(VmExecMode::RtlAccurate),
            VmExecMode::Functional
        );
        assert_eq!(
            VmExecMode::effective_runtime(VmExecMode::Fast),
            VmExecMode::Functional
        );
        assert_eq!(
            VmExecMode::effective_runtime(VmExecMode::Debug),
            VmExecMode::Debug
        );
        assert_eq!(
            VmExecMode::effective_runtime(VmExecMode::Functional),
            VmExecMode::Functional
        );
    }

    #[test]
    fn runtime_uart_console_and_bus_transaction() {
        let dir = std::env::temp_dir().join(format!(
            "mivon_gui_rt_uart_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = "[machine]\nname = \"t\"\narchitecture = \"riscv32\"\nprofile = \"default\"\n\n\
                   [execution]\nengine = \"interpreter\"\nmode = \"functional\"\n\n\
                   [cpu]\nimplementation = \"riscv32\"\ncores = 1\n\n\
                   [memory]\nbase = 0x80000000\nram = \"1MiB\"\nrom = \"0B\"\n";
        std::fs::write(dir.join("machine.toml"), cfg).unwrap();
        // lui x5,0x10000 ; addi x6,x0,'H' ; sb x6,0(x5) ; ebreak
        let words: [u32; 4] = [0x1000_02B7, 0x0480_0313, 0x0062_8023, 0x0010_0073];
        let mut boot = Vec::new();
        for w in words {
            boot.extend_from_slice(&w.to_le_bytes());
        }
        let boot_path = dir.join("boot.bin");
        std::fs::write(&boot_path, &boot).unwrap();

        let mut rt = VmRuntime::build(&dir, "t", Some(&boot_path), VmExecMode::Functional).unwrap();
        assert!(rt.runtime_devices.iter().any(|d| d.kind == "uart16550"));
        assert!(rt.runtime_devices.iter().any(|d| d.kind == "clint"));
        assert!(rt.runtime_devices.iter().any(|d| d.kind == "plic"));
        assert!(rt.runtime_devices.iter().any(|d| d.kind == "block"));
        rt.start(&[], 100).unwrap();
        assert!(rt.halted);
        assert!(rt.console.contains('H'), "console={:?}", rt.console);
        let uart = rt
            .runtime_devices
            .iter()
            .find(|d| d.kind == "uart16550")
            .unwrap();
        assert!(uart.writes >= 1);
        let txs = rt.transactions();
        assert!(
            txs.iter().any(|t| t.addr == 0x1000_0000),
            "transaksi UART MMIO harus tercatat"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn mode_badges_and_labels() {
        for m in [
            VmExecMode::RtlAccurate,
            VmExecMode::Functional,
            VmExecMode::Fast,
            VmExecMode::Debug,
        ] {
            assert!(!m.badge().is_empty());
            assert!(!m.label().is_empty());
            assert!(!m.accuracy().is_empty());
        }
        assert_eq!(VmExecMode::default(), VmExecMode::Functional);
        assert_eq!(VmRunState::default(), VmRunState::Stopped);
        assert_eq!(VmDebugTab::default(), VmDebugTab::Registers);
    }
}
