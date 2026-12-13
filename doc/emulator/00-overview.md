# 00 — Identitas & Filosofi

> **Status dokumen**: desain (redesign). Ini adalah arah arsitektur, **bukan**
> klaim bahwa seluruh kemampuan sudah tersedia. Lihat
> [11-validation-roadmap.md](11-validation-roadmap.md) untuk status implementasi
> yang jujur per tanggal penulisan.

## Mivon FSV

**RTL-Based Full-System Virtualization**

VIRTUAL HARDWARE · SYSTEM EXECUTION · HARDWARE VALIDATION

**Core principle**

> Software runs on virtual hardware. Virtual hardware is defined by RTL.
> RTL behavior is observable, reproducible, and verifiable.

Perubahan fundamental: `mivon-emu` **tidak lagi** diposisikan sebagai emulator
perangkat atau sekadar CPU emulator. Ia menjadi **platform Full-System
Virtualization** yang menjadikan RTL sebagai **sumber kebenaran** perangkat
keras virtual.

Artinya, sistem operasi tidak dijalankan hanya melalui simulasi instruksi CPU.
Seluruh komputer virtual dibangun dari model perangkat keras berbasis RTL:
CPU, MMU, interrupt controller, memory subsystem, bus, storage, hingga
peripheral.

### Target akhir

- Menjalankan Linux, Windows, BSD, dan keluarga sistem operasi lain.
- Menjalankan Android: boot, kernel, userspace, dan lingkungan aplikasi.
- Mendukung ISA berbeda **tanpa** memaksakan semuanya ke satu model ISA.
- Mendukung VM dengan perangkat keras yang dapat dikonfigurasi.
- Menggunakan RTL sebagai landasan validasi dan observasi perilaku hardware.
- Menghubungkan hasil pengujian dengan ekosistem Mivon, FPGA, dan ASIC.

### Yang harus dipertahankan

Filosofi Mivon bukan "menjalankan software secepat mungkin". Mivon dibangun
sebagai platform **virtual silicon** dan **hardware validation**. Kecepatan
penting, tetapi **kebenaran fungsional, reproduktibilitas, observabilitas, dan
kesesuaian perilaku hardware** tetap menjadi prioritas.

## Filosofi lama → implementasi baru

| Filosofi lama             | Implementasi baru                        |
| ------------------------- | ---------------------------------------- |
| Virtual silicon           | Full RTL hardware platform               |
| Hardware-first            | RTL sebagai sumber kebenaran             |
| Correctness-first         | Functional dan architectural correctness |
| Reproducibility           | Deterministic execution dan snapshot     |
| Observability             | Signal, transaction, dan event tracing   |
| Hardware validation       | VM → RTL → FPGA → ASIC                   |
| Architecture independence | ISA-specific platform implementation     |
| Enterprise evaluation     | Instrumentasi dan analisis sistem        |

## Definisi

**Mivon is an RTL-based full-system virtualization and virtual-silicon platform
designed to execute complete operating systems on configurable virtual hardware
architectures. It provides hardware-level execution, system observability,
deterministic replay, and cross-platform hardware validation through a unified
RTL-driven environment.**

### Primary objectives

1. Full-system OS execution.
2. Multi-ISA hardware architecture.
3. RTL-native hardware execution.
4. Android dan desktop OS compatibility.
5. Hardware debugging dan analysis.
6. Virtual-to-physical hardware validation.
7. Reproducible hardware experiments.

## Tiga batas desain (jangan dilanggar)

1. **Mivon bukan QEMU dengan RTL tambahan.**
   RTL harus menjadi pusat eksekusi hardware, bukan dekorasi di atas CPU
   emulator.
2. **Mivon bukan sekadar OS emulator.**
   OS adalah software di atas virtual hardware. Mivon juga platform
   pengembangan dan validasi hardware.
3. **Mivon bukan sekadar simulator SystemVerilog.**
   Mivon memiliki full-system lifecycle: boot, execute, debug, snapshot,
   replay, profiling, dan hardware validation.

## Keputusan teknis yang dikunci (architectural invariants)

| Keputusan             | Nilai                               |
| --------------------- | ----------------------------------- |
| Bahasa utama          | Rust                                |
| RTL                   | SystemVerilog (VHDL/SystemC menyusul) |
| Source of truth       | RTL                                 |
| Execution model       | Event-driven + cycle-based          |
| ISA architecture      | Independent implementation          |
| Machine configuration | Declarative TOML                    |
| Guest interface       | Standard hardware interface         |
| VM lifecycle          | Centralized manager                 |
| Trace                 | Native structured trace             |
| Cache                 | Content-addressed RTL cache         |
| Reproducibility       | Deterministic execution             |
| Validation            | Differential + regression + fuzzing |

**Keputusan khusus:** jangan menjadikan QEMU atau KVM sebagai sumber kebenaran
hardware Mivon. Keduanya boleh menjadi referensi kompatibilitas atau pembanding
pengujian, tetapi **tidak boleh menggantikan** RTL Execution Engine.

## Status Alpha Enterprise

Mivon tetap memakai pendekatan **Alpha Enterprise**: Mivon 0.1 tidak perlu
berpura-pura menjadi produk stabil yang sudah mendukung semua perangkat keras.
Batasan, kompatibilitas, dan hasil pengujian harus transparan.

- Fitur yang belum ada ditandai ⏳, bukan disembunyikan.
- Angka performa harus berasal dari benchmark nyata, bukan proyeksi.
- Istilah "semua OS" adalah **target kompatibilitas jangka panjang**, bukan
  jaminan bahwa semua OS langsung bisa boot.

## Peta dokumen

| File | Isi |
| --- | --- |
| [00-overview.md](00-overview.md) | Identitas, filosofi, invariants (dokumen ini) |
| [01-architecture.md](01-architecture.md) | Arsitektur berlapis & pemisahan tanggung jawab |
| [02-machine-architecture.md](02-machine-architecture.md) | Multi-ISA: ISA, microarchitecture, platform |
| [03-rtl-runtime.md](03-rtl-runtime.md) | Mivon RTL Runtime (MRR), MHIR, execution mode |
| [04-devices.md](04-devices.md) | Arsitektur device full-system |
| [05-android-platform.md](05-android-platform.md) | Mivon Android Platform (MAP) |
| [06-os-compatibility.md](06-os-compatibility.md) | Machine profile & guest compatibility contract |
| [07-repository-layout.md](07-repository-layout.md) | Struktur repository & crate |
| [08-configuration.md](08-configuration.md) | Konfigurasi TOML & environment variable |
| [09-cli.md](09-cli.md) | Redesign CLI machine lifecycle |
| [10-observability.md](10-observability.md) | Observability, debugger, recording |
| [11-validation-roadmap.md](11-validation-roadmap.md) | Validasi hardware, roadmap, status |
