#![allow(warnings)]
//! Mivon VM — Unified emulator + virtualization manager.
//!
//! Menggabungkan `mivon-emu` (RTL Runtime / Hardware-Software Emulator,
//! EMULATOR.md) dan `mivon-machine` (Virtualization Manager, doc/emulator/09-cli.md)
//! ke dalam satu crate.
//!
//! R0: **MHIR (Mivon Hardware IR)** — ekstraksi struktur hardware dari
//! `IrDesign` (clock/reset/register/memory/device) lengkap dengan back-pointer
//! ke source RTL, plus dump text (memory map / MHIR). Di atas MHIR inilah
//! Machine Engine (CPU interpreter/JIT, Device ABI, co-simulation) dibangun
//! pada fase berikutnya.
//!
//! Pipeline: `IrDesign` (mivon-ir) → `mhir::extract` → `MhirDesign` → `dump`.
//! Aturan 1 file = 1 tanggung jawab: types / backptr / extract / dump terpisah.
//!
//! Machine lifecycle: create/list/inspect/start/stop/reset/snapshot/restore/
//! clone/export/import. Satu machine = satu direktori berisi `machine.toml` +
//! `state.json` (+ `snapshots/`, `traces/`, `logs/` menyusul).
//!
//! Aturan 1 file = 1 tanggung jawab:
//! - `state`   — bentuk state persisten (`state.json`).
//! - `manager` — operasi filesystem: create/list/inspect.
//! - `runner`  — eksekusi machine (delegasi ke CPU/device di emulator).
//! - `trace`   — record/replay eksekusi machine (checkpoint).

pub mod acpi;
pub mod acpi_aml;
pub mod apic;
pub mod block;
pub mod bus;
pub mod clint;
pub mod config;
pub mod cpu;
pub mod display;
pub mod dts;
pub mod dump;
pub mod elf;
pub mod gdb;
pub mod ioapic;
pub mod iso;
pub mod machine;
pub mod manager;
pub mod mem;
pub mod mhir;
pub mod mmio;
pub mod opensbi;
pub mod pe;
pub mod pic;
pub mod pit;
pub mod plic;
pub mod runner;
pub mod serial;
pub mod snapshot;
pub mod soc;
pub mod state;
pub mod trace;
pub mod transaction;
pub mod uefi;
pub mod uefi_x86;
pub mod virtio_blk;
pub mod x2apic;

pub use manager::{MachineDetails, Manager};
pub use runner::{RunOptions, RunOutcome};
pub use state::{MachineState, MachineStatus};
pub use trace::{record, replay, CheckpointEntry, TraceMeta};
