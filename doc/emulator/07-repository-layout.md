# 07 — Struktur Repository & Codebase

Pemisahan virtualization, RTL execution, hardware platform, dan guest
compatibility. **Jangan** memasukkan semuanya ke satu crate besar. MRR harus
bisa dipakai tanpa menjalankan Virtualization Manager.

## Target tree

```
mivon-emu/
│
├── crates/
│   ├── virtualization/
│   │   ├── manager/
│   │   ├── machine/
│   │   ├── lifecycle/
│   │   ├── snapshot/
│   │   └── migration/
│   │
│   ├── rtl/
│   │   ├── frontend/
│   │   ├── elaboration/
│   │   ├── ir/
│   │   ├── runtime/
│   │   ├── scheduler/
│   │   ├── timing/
│   │   └── codegen/
│   │
│   ├── architecture/
│   │   ├── riscv64/
│   │   ├── aarch64/
│   │   ├── x86_64/
│   │   └── arm32/
│   │
│   ├── hardware/
│   │   ├── cpu/
│   │   ├── memory/
│   │   ├── mmu/
│   │   ├── interrupt/
│   │   ├── interconnect/
│   │   ├── dma/
│   │   └── peripherals/
│   │
│   ├── devices/
│   │   ├── virtio/
│   │   ├── storage/
│   │   ├── network/
│   │   ├── display/
│   │   ├── usb/
│   │   ├── audio/
│   │   └── input/
│   │
│   ├── firmware/
│   │   ├── bootrom/
│   │   ├── uefi/
│   │   ├── device-tree/
│   │   └── acpi/
│   │
│   ├── platforms/
│   │   ├── linux/
│   │   ├── windows/
│   │   ├── android/
│   │   └── embedded/
│   │
│   ├── observability/
│   │   ├── trace/
│   │   ├── waveform/
│   │   ├── transaction/
│   │   ├── profiling/
│   │   └── debugger/
│   │
│   ├── validation/
│   │   ├── differential/
│   │   ├── compliance/
│   │   ├── fuzzing/
│   │   ├── regression/
│   │   └── hardware-parity/
│   │
│   └── api/
│
├── machines/
│   ├── riscv64/
│   ├── aarch64/
│   └── x86_64/
│
├── rtl/
│   ├── processors/
│   ├── memory/
│   ├── interconnect/
│   └── peripherals/
│
├── firmware/
├── images/
├── configs/
├── tests/
├── benchmarks/
├── tools/
├── docs/
│
├── Cargo.toml
└── README.md
```

## Tanggung jawab crate

| Crate | Tanggung jawab |
| --- | --- |
| `virtualization` | Lifecycle VM, konfigurasi, snapshot, topologi |
| `rtl` | RTL execution (frontend → IR → scheduler → timing → codegen) |
| `architecture` | ISA-specific architectural implementation |
| `hardware` | Hardware subsystem (CPU, memory, MMU, interrupt, bus, DMA) |
| `devices` | Virtual device interface dan implementasi |
| `firmware` | Firmware dan boot (Boot ROM, UEFI, DT, ACPI) |
| `platforms` | Guest OS integration (profil, boot config, compatibility) |
| `observability` | Debugging, trace, waveform, profiling |
| `validation` | Correctness dan hardware validation |
| `api` | Public interface |

## Catatan penting

> `platforms/android` **bukan** tempat mengimplementasikan Android. Isinya:
> integrasi, profil machine, boot configuration, compatibility checks, dan
> tooling Android.

Demikian juga `platforms/windows` bukan implementasi Windows — hanya profil,
firmware expectation, dan pemeriksaan kompatibilitas.

## Aturan 1 file = 1 tanggung jawab

Setiap file source punya satu tanggung jawab yang jelas. Hindari file monolitik
(>1000 LOC dengan banyak tanggung jawab). Bila sebuah modul tumbuh, pecah
menjadi submodul sebelum menambah fitur.

## Pemetaan dari kode saat ini

Redesign tidak dilakukan dengan menulis ulang semuanya sekaligus. Modul yang
sudah ada dipetakan ke target:

| Modul sekarang (`crates/mivon-emu/src`) | Target crate |
| --- | --- |
| `mhir/` | `rtl/ir` (atau `hardware` bila sudah stabil) |
| `cpu/riscv32.rs` | `architecture/riscv64` (RV32 sebagai subset/varian) |
| `cpu/x86/` (sub-modul: arith/disk/ea/exec/ops/step/fetch/group0f/interrupt/mem/port/reg/snapshot/stack/string, pecah dari `cpu/x86.rs` 7074 baris) | `architecture/x86_64` |
| `cpu/rtl/` (sub-modul: compile/engine/snapshot/uart/cpu_core, pecah dari `cpu/rtl.rs` 51.8k baris) | `rtl/runtime` |
| `cpu/jit.rs` | `rtl/codegen` atau `architecture/*/jit` |
| `mem.rs` | `hardware/memory` |
| `pic.rs`, `pit.rs` | `hardware/interrupt` / `hardware/peripherals` |
| `serial.rs` | `devices/` |
| `display/` (sub-modul: config/vga/tests, pecah dari `display.rs` 1167 baris) | `devices/` |
| `elf.rs`, `iso.rs` | `firmware/` |
| `machine.rs` | `virtualization/machine` |
| `snapshot.rs` | `virtualization/snapshot` |
| `config.rs` | `virtualization/manager` + `api` |
| `dump.rs` | `observability` |

Realisasi bertahap yang sudah ada:

| Target | Status |
| --- | --- |
| `crates/mivon-machine` (virtualization/manager slice: state, lifecycle create/list/inspect) | ✅ |
| `crates/mivon-emu` (RTL runtime + arsitektur + hardware + devices, masih satu crate) | ✅ (belum dipecah) |

Migrasi dilakukan bertahap dengan test hijau di setiap langkah; lihat
[11-validation-roadmap.md](11-validation-roadmap.md).

## Prinsip dependensi

```
api → virtualization → rtl → hardware
                     ↘ architecture
       devices → hardware
       firmware → hardware
       platforms → api (bukan sebaliknya)
       observability → semua (read-only)
```

- `rtl` tidak boleh bergantung pada `virtualization`.
- `architecture` tidak boleh bergantung pada `platforms`.
- `platforms` tidak boleh menyentuh internal `rtl`.
- `observability` boleh membaca, tidak boleh mengubah alur eksekusi.
