# 02 — Machine Architecture: Multi-ISA

Perubahan paling penting: **memisahkan ISA, CPU microarchitecture, dan machine
platform**.

Jangan membuat satu CPU universal yang dipaksa menjalankan x86, ARM, dan
RISC-V. Itu merusak filosofi arsitektur independen.

## Tiga lapisan

### Layer A — ISA Architecture

Definisi instruction set dan **architectural behavior** (state yang terlihat
software: register, CSR, exception, memory model).

- RISC-V (RV32/RV64)
- x86-64
- AArch64
- ARM32

ISA tidak menentukan pipeline. ISA adalah kontrak.

### Layer B — CPU Microarchitecture

Implementasi CPU dalam **RTL**, bukan translasi ISA. Lapisan ini memuat:

- Pipeline architecture
- Register file
- Branch prediction
- MMU / TLB
- Cache hierarchy
- Exception / interrupt
- Atomic operations
- Privilege levels

Dua implementasi boleh memenuhi ISA yang sama dengan performa berbeda. Yang
dijamin adalah perilaku arsitekturalnya, bukan siklus per siklusnya.

### Layer C — Machine Platform

Komposisi seluruh hardware menjadi sebuah komputer virtual:

- Memory map
- Interrupt topology
- Bus topology
- DMA
- Storage controller
- Network controller
- Firmware interface
- Device discovery

Layer C inilah yang dilihat guest OS sebagai "papan" (board) dan dikonfigurasi
lewat machine profile ([06-os-compatibility.md](06-os-compatibility.md)) serta
TOML ([08-configuration.md](08-configuration.md)).

## Target arsitektur

| Architecture | Target penggunaan           | Prioritas |
| ------------ | --------------------------- | --------- |
| RISC-V 64    | Linux, BSD, custom OS       | P0        |
| AArch64      | Android, Linux, BSD         | P0        |
| x86-64       | Windows, Linux, BSD         | P1        |
| ARM32        | Android legacy, embedded OS | P2        |

Prioritas adalah **urutan pengembangan**, bukan pembatasan kemampuan akhir.

## Mengapa AArch64 menjadi prioritas Android?

Android modern umumnya berjalan pada ARM64. Tetapi menjalankan Android bukan
sekadar menyediakan CPU ARM. Diperlukan:

- ARMv8-A atau implementasi ARM64 yang kompatibel.
- Exception levels dan privilege model.
- MMU dan virtual memory.
- Generic Interrupt Controller (GIC).
- Generic Timer.
- PSCI untuk power management.
- Device Tree atau mekanisme platform discovery.
- Storage, networking, dan graphics.
- Kernel compatibility dan Android userspace requirements.

Android juga bergantung pada vendor interface, HAL, graphics stack, dan
terkadang layanan Google. Karena itu kompatibilitas Android harus dipisahkan:

| Tingkat | Arti |
| --- | --- |
| Bootability | Kernel + init berhasil sampai userspace awal |
| Userspace compatibility | Bionic, ART, system services berjalan |
| Graphics | DRM/KMS + GPU interface menghasilkan frame |
| Google Mobile Services | Layanan Google (lisensi terpisah, bukan otomatis) |

Tidak semuanya otomatis tersedia hanya karena kernel berhasil boot.

## Prinsip implementasi per ISA

1. **Satu ISA = satu implementasi arsitektur.** Tidak ada "mode kompatibilitas
   silang" yang menyamar sebagai ISA lain.
2. **State arsitektural eksplisit.** Register, CSR, privilege, exception, dan
   memory ordering harus bisa di-snapshot dan di-replay.
3. **Microarchitecture boleh berbeda.** Interpreter, JIT, dan RTL-linked adalah
   tiga realisasi berbeda dari kontrak ISA yang sama.
4. **Platform tidak bocor ke ISA.** Memory map dan device topology adalah
   urusan Layer C, bukan Layer A.
5. **Compliance test per ISA.** Setiap ISA punya test kepatuhan sendiri sebelum
   dinyatakan "mendukung" sebuah OS.

## Mode realisasi CPU (kontrak yang sama)

| Mode | Realisasi | Kegunaan | Status |
| --- | --- | --- | --- |
| Interpreter | Model software Rust | Bring-up, verifikasi, debug | ✅ RV32; ⏳ RV64/ARM64/x86-64 penuh |
| JIT | Block translation (Cranelift) | Kecepatan untuk OS nyata | ⏳ stub |
| RTL-linked | RTL user dieksekusi engine RTL | Akurasi siklus, CPU kustom | ✅ picorv32-style |
| Hybrid | JIT untuk komputasi, RTL untuk device | Kombinasi cepat + akurat | ⏳ |

Semua mode memenuhi trait `CpuCore` yang sama, sehingga `Machine` tidak peduli
realisasi mana yang dipakai.

## Yang belum boleh diklaim

- "Mendukung x86-64" **belum** benar selama decoding instruksi 64-bit (REX,
  operand 64-bit, RIP-relative, GPR r8–r15) belum ada. Yang ada saat ini:
  real mode 16-bit, protected mode 32-bit, dan translasi paging long mode.
- "Mendukung AArch64" belum benar sampai ada implementasi RTL/CPU ARM64,
  GIC, Generic Timer, dan PSCI.
- "Mendukung Android" belum benar sampai boot chain AOSP ARM64 berjalan sampai
  userspace ([05-android-platform.md](05-android-platform.md)).
