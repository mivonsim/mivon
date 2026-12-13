# EMULATOR.md — Mivon FSV (RTL-Based Full-System Virtualization)

> **Dokumen ini telah dipecah.** Isi lengkap kini berada di
> [`doc/emulator/`](doc/emulator/), 12 file dengan satu tanggung jawab per file.
> File ini hanya menjadi pintu masuk dan peta referensi.

**Status:** desain (redesign). Bukan klaim rilis stabil. Lihat status
implementasi yang jujur di [doc/emulator/11-validation-roadmap.md](doc/emulator/11-validation-roadmap.md).

**Core principle**

> Software runs on virtual hardware. Virtual hardware is defined by RTL.
> RTL behavior is observable, reproducible, and verifiable.

## Daftar dokumen

| File | Isi |
| --- | --- |
| [00-overview.md](doc/emulator/00-overview.md) | Identitas, filosofi, definisi, architectural invariants |
| [01-architecture.md](doc/emulator/01-architecture.md) | Arsitektur berlapis, pemisahan tanggung jawab, co-simulation |
| [02-machine-architecture.md](doc/emulator/02-machine-architecture.md) | Multi-ISA: ISA / microarchitecture / machine platform |
| [03-rtl-runtime.md](doc/emulator/03-rtl-runtime.md) | Mivon RTL Runtime (MRR), MHIR, execution mode, performa |
| [04-devices.md](doc/emulator/04-devices.md) | Device full-system: RTL-native vs virtual platform, bus, memory |
| [05-android-platform.md](doc/emulator/05-android-platform.md) | Mivon Android Platform (MAP), boot chain, compatibility |
| [06-os-compatibility.md](doc/emulator/06-os-compatibility.md) | Machine profile + guest compatibility contract |
| [07-repository-layout.md](doc/emulator/07-repository-layout.md) | Struktur repository, crate, aturan dependensi |
| [08-configuration.md](doc/emulator/08-configuration.md) | Konfigurasi TOML, `[rtl]`, environment variables, prioritas |
| [09-cli.md](doc/emulator/09-cli.md) | Redesign CLI machine lifecycle + kompatibilitas `mivon emu` |
| [10-observability.md](doc/emulator/10-observability.md) | Signal/bus/CPU/profiler/recorder, trace & replay |
| [11-validation-roadmap.md](doc/emulator/11-validation-roadmap.md) | UTBH, differential testing, roadmap, status, risiko, benchmark |

## Peta referensi § lama → dokumen baru

Komentar kode lama masih memakai nomor section `EMULATOR.md §N`. Pemetaan:

| § lama | Topik | Dokumen baru |
| --- | --- | --- |
| §1–§3, §25 | Ringkasan, prinsip, keputusan | `00-overview.md` |
| §4 | MHIR | `03-rtl-runtime.md` |
| §5, §6, §18, §19 | Machine definition, dua jalur, arsitektur software, API | `01-architecture.md` |
| §7.1 | RTL engine (Tier A/B) | `03-rtl-runtime.md` |
| §7.2 | CPU 4 mode | `02-machine-architecture.md`, `03-rtl-runtime.md` |
| §7.3, §9, §10 | Co-sim MMIO, Device ABI, Direct RTL Device | `04-devices.md` |
| §8, §20 | Mode CLI, CLI & project file, status | `09-cli.md` |
| §11 | Memory subsystem | `04-devices.md` |
| §12 | OS services & boot flow | `06-os-compatibility.md`, `05-android-platform.md` |
| §13 | Keamanan & sandbox | `04-devices.md` |
| §14, §15, §16 | Snapshot, determinisme, time engine | `03-rtl-runtime.md`, `11-validation-roadmap.md` |
| §17 | Cross-layer debugger | `10-observability.md` |
| §21 | Roadmap | `11-validation-roadmap.md` |
| §22, §23 | Risiko, benchmark | `11-validation-roadmap.md` |
| §24 | Relasi dengan fitur Mivon | `01-architecture.md`, `03-rtl-runtime.md` |

## Tiga batas desain

1. Mivon bukan QEMU dengan RTL tambahan.
2. Mivon bukan sekadar OS emulator.
3. Mivon bukan sekadar simulator SystemVerilog.

RTL adalah sumber kebenaran; OS berjalan di atas virtual hardware; hardware itu
bisa divalidasi lintas VM, RTL simulation, FPGA, dan ASIC.
