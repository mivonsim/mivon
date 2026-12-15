# 11 — Hardware Validation & Roadmap

## Identitas pembeda: validasi hardware

Mivon bukan hanya alat menjalankan OS. Workload hardware yang sama harus bisa
dijalankan pada VM, RTL simulator, FPGA, dan silicon untuk membandingkan
perilaku.

```
UTBH / HARDWARE TEST WORKLOAD
        │
        ├── Mivon VM            virtual hardware
        ├── RTL Simulation      RTL behavior
        ├── FPGA                physical implementation
        └── ASIC / Silicon      real hardware
        │
        ▼
VALIDATION & DIFFERENTIAL ANALYSIS
Correctness · Performance · Timing · Regression
```

### UTBH

**UTBH** (Unified Test Bench Harness) adalah satu definisi test + satu
workload yang dijalankan di semua target.

Aturan:

- UTBH berada **di dalam guest environment**.
- UTBH memakai **Mivon Hardware API** — bukan internal RTL Runtime atau host
  runner secara langsung.
- Satu test definition, banyak backend.
- Hasil dibandingkan secara struktural, bukan sekadar "lulus/gagal".

## Validation pyramid

| Tingkat | Yang divalidasi | Biaya |
| --- | --- | --- |
| Unit test | Modul individual | Rendah |
| Machine smoke boot | Satu OS mencapai milestone | Sedang |
| Differential VM ↔ RTL | Perilaku hardware sama | Tinggi |
| Regression | Tidak ada kemunduran | Sedang (CI) |
| Hardware parity (FPGA/ASIC) | Perilaku fisik sama | Sangat tinggi |

## Differential testing

Prinsip:

1. **First divergence.** Laporkan titik divergensi pertama, bukan hanya hasil
   akhir berbeda.
2. **Trace sebagai artefak.** Simpan trace kedua sisi untuk analisis.
3. **Determinisme wajib.** Differential tanpa determinisme tidak bermakna.
4. **QEMU/KVM hanya pembanding.** Bukan sumber kebenaran hardware.

## Roadmap pengembangan

Jangan mengejar semua ISA, Windows, Android, GPU, dan perangkat virtual
sekaligus. Itu cara efektif menghasilkan codebase besar yang tidak
menyelesaikan satu boot sequence pun.

### Phase 0 — Architecture Foundation

- Redesign Mivon-EMU.
- Memisahkan Virtualization Manager dan RTL Runtime.
- Menetapkan Machine Interface.
- Menetapkan hardware device contract.
- Deterministic execution.
- Snapshot dan state management.

### Phase 1 — RTL Full-System Core

- CPU RTL.
- MMU.
- RAM dan memory controller.
- Interrupt controller.
- Bus interconnect.
- Timer dan UART.
- Firmware boot.
- Linux minimal berhasil boot.

**Milestone:** satu OS menjalankan userspace secara konsisten.

### Phase 2 — Multi-Architecture

- AArch64.
- RISC-V 64.
- x86-64.
- ARM32.
- ISA compliance testing.
- Platform-specific firmware.

**Milestone:** OS yang kompatibel berjalan di beberapa arsitektur secara
independen.

### Phase 3 — Android Platform

- ARM64 machine.
- Android boot chain.
- Kernel compatibility.
- Storage dan networking.
- Display.
- Touchscreen.
- Android userspace.
- Graphics integration.

**Milestone:** Android AOSP boot sampai launcher dan menjalankan aplikasi dasar.

### Phase 4 — OS Compatibility

- Windows.
- Linux distributions.
- BSD.
- Android variants.
- Embedded operating systems.
- Firmware compatibility.

**Milestone:** compatibility matrix dengan hasil boot dan runtime terukur.

### Phase 5 — Hardware Validation Ecosystem

- UTBH integration.
- Differential testing.
- RTL-to-FPGA validation.
- FPGA-to-ASIC comparison.
- Hardware performance counters.
- Advanced trace dan replay.

## Status implementasi saat ini

> Diverifikasi pada 2026-12-13 dengan `cargo test -p mivon-emu`.
> Status ini **snapshot**, bukan janji. Selalu cek kode dan test terkini.

### Ringkasan test

| Metrik | Nilai |
|--------|-------|
| Test di crate (`#[test]`) | 259 |
| Lulus (default features) | 254 |
| Gagal | 1 (pre-existing) |
| Ignored | 4 |
| Gagal pre-existing | `cpu::x86::tests::test_pae_write_protect_4kb` — `page fault @0x7ffc (write)` |

Kegagalan PAE tersebut sudah ada sebelum redesign dan **bukan** regresi dari
perubahan dokumen/arsitektur. 2 test JIT hanya aktif dengan feature `jit`.

### Log tahap redesign

| Tahap | Isi | Verifikasi | Tanggal |
| --- | --- | --- | --- |
| 0 | Pecah `EMULATOR.md` → `doc/emulator/` (12 file) | link relatif valid | 2026-12-13 |
| 1 | Skema konfigurasi mesin (`[machine]`…`[rtl]`), `parse_size`, presedensi env, base default per arsitektur | 13 unit + 4 e2e (`tests/emu_config_cli.rs`) | 2026-12-13 |
| 2 | `mivon machine create/list/inspect` + crate `mivon-machine` (state.json, machine.toml, JSON output) | 7 unit + 4 e2e (`tests/machine_cli.rs`) | 2026-12-13 |
| 3 | `mivon machine start/stop/reset`: runner RV32 ELF + x86 ISO, transisi status running→stopped | 9 unit + 7 e2e (`tests/machine_cli.rs`) | 2026-12-13 |
| 4 | `machine snapshot/restore` + `--snapshot-load/--snapshot-save` (`MIVSNAP1`, resume deterministik) | 10 unit + 8 e2e (`tests/machine_cli.rs`) | 2026-12-13 |
| 5 | `mivon rtl inspect/validate` (alias MHIR + validasi elaborasi, `--json`) | 3 e2e (`tests/rtl_cli.rs`) | 2026-12-13 |

### Yang sudah ada

| Area | Status | Bukti |
| --- | --- | --- |
| MHIR extraction + dump | ✅ | `mhir/`, `--dump-mhir`, `--dump-memory-map` |
| Anotasi `mivon_region` / `mivon_irq` | ✅ | parser → elaborator → MHIR |
| Memory subsystem (`MemoryPort`, mmap) | ✅ | `mem.rs` |
| ELF loader (32/64 LE) | ✅ | `elf.rs` |
| ISO El Torito boot | ✅ | `iso.rs` |
| Interpreter RV32IM+Zicsr | ✅ | `cpu/riscv32.rs` |
| RTL-linked CPU (picorv32-style) | ✅ | `cpu/rtl.rs` |
| Direct RTL Device (UART store/read) | ✅ | `examples/rtl/` |
| Interrupt device RTL (UART bit 3, timer bit 4) | ✅ | `examples/rtl/` |
| Snapshot mesin (RV32/x86/RTL) | ✅ | `snapshot.rs`, `MIVSNAP1` |
| UART 16550 + `--serial` | ✅ | `serial.rs` |
| VGA text 80x25 + window | ✅ | `display.rs` |
| x86 real mode + protected mode 32-bit | ✅ | `cpu/x86.rs` |
| IDT 32-bit + PIC 8259A + PIT 8254 | ✅ | `pic.rs`, `pit.rs` |
| Paging 32-bit + PAE + long-mode translation | ✅ | `cpu/x86.rs` |
| MSR + EFER + CR 64-bit | ✅ | `cpu/x86.rs` |

### Yang belum ada (jangan diklaim)

| Area | Status | Dampak |
| --- | --- | --- |
| Decoding instruksi x86-64 (REX, operand 64-bit, RIP-relative, r8–r15) | ⏳ | Kernel amd64 belum bisa boot |
| JIT / compiled execution | ⏳ stub | Performa OS nyata belum memadai |
| TLB / softmmu | ⏳ | Paging lambat (walk per akses) |
| APIC / IO-APIC / ACPI / UEFI | ⏳ | Windows modern belum bisa boot |
| AArch64 CPU + GIC + Generic Timer + PSCI | ⏳ | Android belum bisa boot |
| Virtio block/net, NVMe, USB, audio, input | ⏳ | Device platform belum lengkap |
| SMP / multi-core | ⏳ | OS SMP belum berjalan |
| Trace terstruktur native + replay penuh | ⏳ | Observability baru sebagian |
| Parallel RTL determinism | ⏳ | Belum ada |
| Timing model penuh | ⏳ | Mode `timing` belum lengkap |

## Risiko & mitigasi

| Risiko | Dampak | Mitigasi |
| --- | --- | --- |
| MHIR ekstraksi tidak lengkap | Machine salah | Anotasi eksplisit + deteksi struktural; fallback eksplisit |
| Performa RTL execution | Boot OS tidak praktis | Benchmark nyata; compiled execution; event batching |
| Decoding CPU sulit (privilege, atomics) | ISA molor | Interpreter benar dulu; translate per blok; differential vs RTL |
| Interrupt/timing OS sensitif | Hang/gagal boot | Tick berbasis instruksi; verifikasi bertahap |
| SoC RTL kompleks tak ter-elaborasi | Phase 1 tersendat | Target bergantian: picorv32 → Ibex → cva6 |
| Sandbox bocor | Keamanan | Semua akses host lewat boundary + izin eksplisit |
| Non-determinisme | Replay gagal | Virtual time murni + seed; I/O host dicatat |
| Scope x86/Windows besar | Molor | Dinyatakan eksplisit; Linux RISC-V menutup verifikasi inti |

## Benchmark target

| Benchmark | Target |
| --- | --- |
| Tier B eval rate (cva6-scale) | ≥ 100 MHz cycle (single-thread) |
| JIT IPC vs interpreter | ≥ 5–10× |
| Boot Linux (vmlinux+initrd) | < 30 s (functional) |
| Boot ISO Linux | < 60 s |
| Snapshot save/restore | < 1 s |
| Replay determinism | bit-identik antar run (seed sama) |

Target ini adalah **gambaran arah**, bukan hasil terukur. Angka final harus
datang dari benchmark di `benchmarks/` dengan konfigurasi yang dicatat.

## Demo ISO: ubuntu-26.04.1-live-server-amd64.iso

Diundang uji coba langsung pada file ISO yang tersimpan di root repo
(`ubuntu-26.04.1-live-server-amd64.iso`, ~2,9 GB) lewat
`mivon vm --boot-iso <iso> --config <meu> --max-steps N --serial stdio`.

Hasil (2026-12-15):

| Konfigurasi | Hasil |
|-------------|-------|
| RAM 256 MiB, 5 juta instr | max-steps tercapai, pc=0x8b76, belum halt |
| RAM 256 MiB, 30 juta instr | fault `write32 0x424fffd8 unmapped` @ pc=0x57416 (0xE018) |
| RAM 1 GiB, 30 juta instr | fault sama @ pc=0x57416 — **bukan masalah kapasitas RAM** |

Interpretasi:

- ISO berhasil dibaca: parser El Torito (no-emulation boot image) OK, boot image dimuat ke segmen 0xE000.
- CPU x86 interpreter mulai mengeksekusi boot image (pc mencapai 0xE018, sudah melewati MBR).
- Tidak sampai kernel long mode: **instruksi x86-64 inti sudah cukup lengkap** (mov reg/imm, push/pop, jmp/call/ret, syscall/sysret, swapgs, cpuid, rdmsr/wrmsr, lgdt/lidt, paging dasar, **bsf/bsr, cmpxchg, xadd** ditambahkan 2026-12-15). Namun **SIB addressing** (ModRM rm=4 untuk `[disp32]`, `[base+index*scale]`, dipakai berulang oleh GRUB/kernel 64-bit) **belum diimplementasikan**, sehingga alamat linear dihitung salah → fault di luar RAM.
- Fault @ 0x424fffd8 di luar area RAM yang di-load → alamat dihasilkan oleh instruksi dengan addressing yang belum di-decode dengan benar (SIB), atau paging/GDT long mode dari ISO belum terkonstruksi.

Gap yang harus ditutup sebelum OS amd64 boot (lihat juga tabel "Yang belum ada"):

- **SIB addressing** (ModRM rm=4: `[disp32]`, `[base + index*scale]`) — gap langsung penyebab fault demo.
- Decode x86-64 sisa: loop, jcxz/jecxz, cmpxchg8b/cmpxchg16b, enter/leave, pushf/popf (sudah ada sebagian).
- Long mode entry lengkap: GDT 64-bit code segment (L-bit), page table 4-level dari ISO, EFER.LME + CR4.PAE + CR0.PG.
- APIC / IO-APIC / ACPI / UEFI — Windows modern dan kernel linux SMP belum bisa boot.
- TLB / softmmu — paging lambat (walk per akses).
- JIT / compiled execution — performa interpreter terlalu rendah untuk boot OS interaktif.

Target Phase 1 (Linux minimal boot sampai userspace pada machine RTL) **belum tercapai** untuk x86-64; benchmark berikutnya: boot kernel Linux minimal (vmlinux+initrd) < 30 s functional.

## Strategi migrasi dari kode sekarang

1. Dokumentasi (file ini dan seluruh `doc/emulator/`) menjadi acuan.
2. Pisahkan modul yang sudah ada ke crate target secara bertahap.
3. Setiap tahap: test hijau (`cargo nextest run --workspace --features dev`).
4. Jangan menambah fitur besar sebelum batas modul jelas.
5. Setiap regresi perilaku harus punya test baru.

## Definisi "selesai" untuk Phase 1

Phase 1 dianggap selesai hanya bila:

- Satu OS (Linux minimal) boot sampai userspace pada machine RTL.
- Boot tersebut deterministik dan bisa di-snapshot.
- Trace bisa menelusuri MMIO guest sampai source RTL.
- Tidak ada klaim device/ISA yang tidak diuji.
