# 01 — Arsitektur Utama

Arsitektur berlapis dengan **RTL Execution Engine** sebagai pusatnya. Setiap
lapisan punya tanggung jawab tunggal dan kontrak yang eksplisit.

## Diagram lapisan

```
HOST ENVIRONMENT
Linux / Windows / macOS · CLI · GUI · API
        │
        ▼
MIVON VIRTUALIZATION MANAGER
Machine lifecycle · VM configuration · Snapshot · Device topology
        │
        ▼
CORE
RTL EXECUTION ENGINE
RTL elaboration · Scheduling · Evaluation · Timing · State
        │
        ├── RTL CPU            ISA · Pipeline · MMU · Privilege
        ├── Memory System      RAM · Cache · Memory controller
        ├── Interconnect       AXI · AHB · APB · PCIe
        └── RTL Peripherals    UART · Timer · Interrupt · Storage
        │
        ▼
VIRTUAL MACHINE PLATFORM
Firmware · Bootloader · Device Tree / ACPI · Virtual Devices
        │
        ▼
GUEST OPERATING SYSTEM
Linux · Windows · BSD · Android · Other OS
```

## Pemisahan tanggung jawab

| Lapisan | Tugas | **Bukan** tugasnya |
| --- | --- | --- |
| Host | Mengelola dan menjalankan VM (CLI/GUI/API) | Menjalankan instruksi guest |
| Virtualization Manager | Konfigurasi sistem, lifecycle, snapshot, topologi device | Mengimplementasikan CPU atau bus |
| RTL Execution Engine | Menjalankan hardware (evaluasi, scheduling, timing, state) | Mengatur kebijakan VM |
| Virtual Machine Platform | Firmware, bootloader, DT/ACPI, virtual device | Menyembunyikan hardware asli dari guest |
| Guest OS | Software yang berjalan di atas virtual hardware | Mengakses internal simulator |

Aturan penting: **Mivon tidak boleh menyisipkan asumsi internal simulator ke
dalam guest OS.** OS yang berjalan di Mivon harus benar-benar melihat sebuah
komputer virtual — register, interrupt, memory map, dan device yang
didefinisikan oleh platform, bukan "jalan pintas" host.

## Alur eksekusi

1. **Ingest** — RTL user (`.sv`/`.svh`, package, file list) masuk.
2. **Elaborate** — parsing, semantic, hierarchy, parameter resolution.
3. **IR** — netlist, process, signal, dependency, timing model.
4. **Build machine** — RTL + memory map + interrupt topology + firmware.
5. **Execute** — scheduler event-driven / cycle-based menjalankan hardware.
6. **Observe** — trace, waveform, transaction, profiler, debugger.
7. **Persist** — snapshot, replay, export.

## Dua jalur eksekusi di dalam satu platform

Redesign ini **tidak** menghapus dua jalur lama; ia menempatkannya di bawah
satu runtime dengan kontrak semantik yang jelas.

### Jalur A — RTL-accurate

Untuk debugging RTL, verification, waveform, assertion, timing, X/Z
propagation, signal tracing, cycle accuracy.

```
RTL → Elaboration → Hardware IR → RTL Simulator → Event / Cycle Simulation
CPU → ALU → Register File → Cache → AXI → DRAM   (cycle-by-cycle)
```

### Jalur B — Full-system execution

Untuk Linux, Windows, BSD, Android, bootloader, kernel, driver, filesystem,
networking, aplikasi.

```
RTL → Elaboration → Hardware Extraction → Executable Hardware Model
    → Machine → Guest OS
```

Pada jalur B, Mivon tetap **tidak** mengevaluasi setiap gate RTL untuk setiap
instruksi CPU bila model eksekusi yang lebih cepat tersedia — tetapi model itu
**diturunkan dari RTL** dan harus mempertahankan semantik arsitekturalnya.
Model cepat tidak boleh diam-diam mengganti RTL dengan CPU model yang berbeda.

## Co-simulation

Satu run dapat mencampur mode per device:

```
                     Mivon
                       │
            ┌──────────┴──────────┐
            ▼                     ▼
       RTL Engine            Machine Engine
       cycle/event             (cepat)
            │                     │
            └──────────┬──────────┘
                       ▼
                  Co-Simulation
```

Contoh: CPU berjalan cepat, sementara UART, interrupt controller, atau
peripheral kustom berjalan sebagai RTL asli. Saat guest menyentuh MMIO device
RTL, eksekusi berpindah ke model RTL device tersebut, lalu kembali.

## Machine Definition

Dari hasil ekstraksi hardware, Mivon membangun **Machine Definition** yang
menjadi kontrak antara manager dan runtime:

```rust
struct MachineDef {
    name: Symbol,
    cpu: CpuDesc,                  // ISA, mode, reset vector
    memory_map: Vec<MemoryRegion>, // RAM / ROM / MMIO
    bus: BusTopology,              // AXI / AHB / APB / PCIe
    devices: Vec<DeviceInstance>,  // RTL / virtual platform
    interrupts: InterruptTopology, // GIC / PLIC / PIC / APIC
    firmware: Option<FirmwareDesc>,// Boot ROM / UEFI / OpenSBI
    boot: BootDesc,                // boot medium & mode
}
```

OS tamu melihat hasil akhirnya sebagai **komputer sungguhan**: memory map,
interrupt line, bus, dan device yang konsisten.

## Pemetaan ke kode saat ini

| Lapisan | Implementasi yang ada sekarang |
| --- | --- |
| RTL Engine | `mivon-simulator` (`SimulationEngine`, 13-region scheduler), `mivon-sir`, DAG, cycle fusion |
| Hardware extraction | `mivon-emu::mhir` (types / backptr / extract / dump) |
| Machine | `mivon-emu::machine::Machine` + `mem::MemoryMap` |
| CPU | `cpu::riscv32`, `cpu::x86`, `cpu::rtl` (RTL-linked), `cpu::jit` (stub) |
| Device | `serial` (UART 16550), `pic`, `pit`, `display` |
| Firmware/loader | `elf`, `iso` (El Torito), boot image |
| Persistence | `snapshot` (format `MIVSNAP1`) |
| Config | `config` (`.meu` TOML) |
| CLI | `mivon emu` (lihat [09-cli.md](09-cli.md)) |

Target jangka panjang memisahkan lapisan-lapisan ini ke crate terpisah; lihat
[07-repository-layout.md](07-repository-layout.md).
