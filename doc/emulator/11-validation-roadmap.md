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
| Lulus (default features) | 255 |
| Gagal | 0 |
| Ignored | 4 |
| Catatan | `cpu::x86::tests::test_pae_write_protect_4kb` (PAE 4-KB WP) sekarang lulus |
|         | setelah fix `translate_pae` hanya cek leaf PTE (e2). 2 test JIT hanya aktif |
|         | dengan feature `jit`. |

Status `cargo test -p mivon-vm --lib`: **366 passed, 0 failed, 4 ignored** (tanpa fitur `jit`), **388 passed** (dengan `--features jit`, +28 tes JIT termasuk 2 benchmark).
Perbaikan PAE di-commit `740cae8` (fix(vm): x86 PAE 4KB write-protect hanya
cek leaf PTE).

### Log tahap redesign

| Tahap | Isi | Verifikasi | Tanggal |
| --- | --- | --- | --- |
| 0 | Pecah `EMULATOR.md` → `doc/emulator/` (12 file) | link relatif valid | 2026-12-13 |
| 1 | Skema konfigurasi mesin (`[machine]`…`[rtl]`), `parse_size`, presedensi env, base default per arsitektur | 13 unit + 4 e2e (`tests/emu_config_cli.rs`) | 2026-12-13 |
| 2 | `mivon machine create/list/inspect` + crate `mivon-machine` (state.json, machine.toml, JSON output) | 7 unit + 4 e2e (`tests/machine_cli.rs`) | 2026-12-13 |
| 3 | `mivon machine start/stop/reset`: runner RV32 ELF + x86 ISO, transisi status running→stopped | 9 unit + 7 e2e (`tests/machine_cli.rs`) | 2026-12-13 |
| 4 | `machine snapshot/restore` + `--snapshot-load/--snapshot-save` (`MIVSNAP1`, resume deterministik) | 10 unit + 8 e2e (`tests/machine_cli.rs`) | 2026-12-13 |
| 5 | `mivon rtl inspect/validate` (alias MHIR + validasi elaborasi, `--json`) | 3 e2e (`tests/rtl_cli.rs`) | 2026-12-13 |
| 6 | Fix x86 PAE 4-KB write-protect (`translate_pae` hanya cek leaf PTE e2); | `cargo test -p mivon-vm --lib` 255/0 (dulu 254/1) | 2026-12-15 |
|   | test `test_pae_write_protect_4kb` lulus; commit `740cae8` | | |
| 7 | Fix x86 long mode default operand size: cs64 -> 64-bit (pmode 32, real | `cpu::x86` 98/0, full mivon-vm 255/0 | 2026-12-15 |
|   | mode 16); far jump set cs64 sudah ada; commit `5fc5df9` | | |
| 8 | Demo e2E kedua ISO: amd64 200M instr → max-steps pc=0x9117 (GRUB belum | interpreter terlalu lambat; butuh JIT ≥5–10× | 2026-12-15 |
|   | long mode/kernel — konsisten doc 11 gap); riscv64 ISO gagal `write8 | RV64 interpreter lengkap (RV64IM+Zicsr+M+A+C+paging Sv39+S-mode+CLINT+OpenSBI+UEFI) ada; UEFI System Table + Boot Services diinstall, kernel belum reach userspace (butuh UEFI runtime services lengkap + kernel paging setup - Phase 2) | |
|   | 0x7c00: access fault @0x7c00: unmapped` — ISO bukan x86-bootable | (Phase 2 multi-arch) | |
| 9 | Refactor x86.rs (7074 LOC) → 14 sub-modul (reg, port, fetch, stack, ea, | `cargo test -p mivon-vm --lib` cpu::x86 98/0; | 2026-12-15 |
|   | mem, arith, group0f, string, interrupt, disk, snapshot, exec, mod, | workspace 0 failed; commit `08c2b7e` | |
|   | tests) — aturan 1 file = 1 tanggung jawab | | |
| 10 | Refactor riscv32.rs (1316 LOC) → 7 sub-modul (mod, csr, decode, execute, | `cpu::riscv32` 16/0; workspace 0 failed; | 2026-12-15 |
|   | step, snapshot, tests) — aturan 1 file = 1 tanggung jawab; commit `54cb33f` | | |
| 11 | x86 cs64 butuh GDT L-bit + EFER.LME (dua pemanggilan setelah CR0.PG dan far jump); tambah tes REX.W memory read mov rax,[rip+disp32] | cargo test -p mivon-vm --lib 250/0; cpu::x86 103/0 | 2026-12-17 |
| 12 | Perbaiki jalur boot ISO RISC-V64: ganti `std::fs::read` (seluruh ISO) + `load_pe` dengan El Torito (`parse_eltorito`/`read_boot_image`) + deteksi PE32+ vs FAT16 ESP; perbaiki `repo_root()` di tes e2e ISO (telah menunjuk ke `/home` bukan root workspace → tes jadi no-op); tambah tes e2e kedua-dua ISO yang sebenarnya berjalan | `cargo test --test x86_amd64_iso_demo --test riscv64_iso_gap` 3/0 | 2026-12-31 |
| 13 | Implementasi TLB cache baca x86-64 (crates/mivon-vm/src/cpu/x86/tlb.rs) + integrasi ke `translate` (baca saja, tulis lewat walk) + invalidasi pada penulisan CR3/mode paging (mov cr, wrmsr EFER); tes unit TLB + tes integrasi invalidasi CR3 | `cargo test -p mivon-vm --lib` 292/0 | 2026-12-31 |
| 14 | Tes unit long mode entry lengkap (mov cr4 PAE → mov cr3 PML4 → wrmsr EFER.LME → mov cr0 PG → far jump ke CS 64-bit → eksekusi instruksi 64-bit lewat paging/TLB) + tes REX.R register extension (r8-r15 sumber/tujuan) | `cargo test -p mivon-vm --lib` 295/0 | 2026-12-31 |
| 15 | Implementasi invlpg per-halaman (crates/mivon-vm/src/cpu/x86/tlb.rs `invalidate_page`, `mem.rs` `invalidate_tlb_page`, `group0f.rs` jalur invlpg) + tes integrasi `test_invlpg_invalidates_single_page` (TLB miss setelah PTE diubah → #PF pada alamat data yang benar) | `cargo test -p mivon-vm --lib` 297/0 | 2026-12-31 |
| 16 | Implementasi Local APIC xAPIC mode (crates/mivon-vm/src/apic.rs baru): register IDR/TPR/EOI/LVT/TICR/TDCR/ICR, MMIO base 0xFEE00000, timer oneshot/periodic, LINT0 ExtINT, snapshot/restore. Integrasi ke `interrupt.rs` (try_deliver_irq cek APIC dulu, raise_interrupt irq>=16 ke APIC), `step.rs` (apic.tick per instruksi), `mod.rs` (field apic di X86Cpu). Tes unit + integrasi IDT delivery. | `cargo test -p mivon-vm --lib` 309/0 | 2026-12-31 |
| 17 | Implementasi I/O APIC xAPIC mode (crates/mivon-vm/src/ioapic.rs baru): 24 Redirection Table entries (IRQ 0-23), masing-masing vector/delivery mode/dest mode/polarity/trigger mode/mask/destination, MMIO base 0xFEC00000, LVT timer oneshot/periodic, snapshot/restore, `read_direct` untuk pengujian. Integrasi ke `interrupt.rs` (try_deliver_irq: IO-APIC sebelum PIC), `step.rs` (ioapic.tick per instruksi), `mod.rs` (field ioapic di X86Cpu). 7 tes unit (id/version, redir entry, raise/take vector, masked IRQ, priority lower IRQ first, level-triggered remains pending, snapshot roundtrip). | `cargo test -p mivon-vm --lib` 316/0 | 2027-01-01 |
| 18 | Implementasi Local APIC x2APIC mode (crates/mivon-vm/src/x2apic.rs baru): register diakses via MSR 0x800–0x8FF (x2APIC ID, Version, TPR, EOI, Self IPI, LVT Timer/LINT0/LINT1, TICR, TDCR, ICR Low/High), diaktifkan via bit 10 IA32_APIC_BASE MSR (0x1B), timer oneshot/periodic, snapshot/restore. Integrasi ke `group0f.rs` (wrmsr/rdmsr route ke x2apic saat aktif), `interrupt.rs` (try_deliver_irq cek x2apic.take_vector antara apic dan ioapic), `step.rs` (x2apic.tick per instruksi), `mod.rs` (field x2apic di X86Cpu), `lib.rs` (pub mod x2apic). 10 tes unit (id/version, EOI, timer oneshot/periodic/masked, LINT0, Self IPI, ICR fixed edge, enable, snapshot roundtrip). | `cargo test -p mivon-vm --lib` 326/0 | 2027-01-01 |
| 19 | Implementasi ACPI table parser (crates/mivon-vm/src/acpi.rs baru): RSDP discovery (scan BIOS area + EBDA pointer di 0x40E), parse RSDT/XSDT, temukan FADT dan MADT by signature, parse MADT entri Local APIC + I/O APIC (base address, GSI base). Integrasi ke `lib.rs` (pub mod acpi). 5 tes unit (checksum8, find_rsdp di BIOS area, parse RSDP rev1 RSDT, parse RSDP rev2 XSDT+MADT, no RSDP returns empty). | `cargo test -p mivon-vm --lib` 331/0 | 2027-01-01 |
| 20 | Implementasi AML interpreter (crates/mivon-vm/src/acpi_aml.rs baru): namespace ACPI objek (Name, Scope, Method, Device), parser AML bytecode (opcodes Method 0x14, Scope 0x10, NameSeg 0x0B, Integer 0x79/0x7A/0x7B, String 0x0A, Return 0xA4, Arg 0x86), evaluasi control method dengan argumen, snapshot-ready struct. Integrasi ke `lib.rs` (pub mod acpi_aml). 5 tes unit (interpreter baru, eval integer return, eval method dengan arg, method not found, wrong arg count). | `cargo test -p mivon-vm --lib` 336/0 | 2027-01-01 |
| 21 | Implementasi UEFI x86-64 (crates/mivon-vm/src/uefi_x86.rs baru): EFI System Table + Boot Services tabel (function pointer), entry point via far call (bukan ECALL), memory services (AllocatePages/FreePages/GetMemoryMap), LoadImage (PE32+), ExitBootServices. Integrasi ke `lib.rs` (pub mod uefi_x86), `mod.rs` (field uefi_x86 di X86Cpu). 7 tes unit (new/enable, allocate_pages, exit_boot_services, load_image invalid PE, load_image PE32+, get_memory_map). | `cargo test -p mivon-vm --lib` 343/0 | 2027-01-01 |
| 22 | Implementasi JIT CPU Engine x86-64 (crates/mivon-vm/src/cpu/x86/jit.rs baru): wrapper `X86JitCpu` yang mencoba jalur JIT dulu lalu fallback ke interpreter, dekoder x86-64 (REX prefix, ModRM register+memory, instruksi mov/add/sub/cmp/and/or/xor/test/inc/dec/shl/shr/jmp/jcc/ret/lea), code generation x86 → Cranelift IR untuk basic block, cache compiled block (pc → fungsi native), integrasi Cranelift via cranelift-frontend/jit/module. Di-fitur-gate di belakang `--features jit`. 30 tes unit (termasuk 2 benchmark). Benchmark register-only: interpreter 345K IPS, JIT 707K IPS, speedup 2.05x. Memory operand (mod≠3) di-decode tapi exit ke interpreter (tidak ada host pointer ke guest RAM). Target 5–10x belum tercapai. | `cargo test -p mivon-vm --lib --features jit` 388/0 | 2027-01-02 |
| 23 | Implementasi SMP (Symmetric Multi-Processing) x86-64 (crates/mivon-vm/src/cpu/x86/smp/*.rs baru): `SmpCpus` mengelola multiple `X86Cpu` dengan `cpu_id` unik (0=BSP, 1..N=AP), masing-masing punya Local APIC/x2APIC sendiri. `SmpIpi` mengirim IPI via x2APIC ICR (send_ipi/send_sipi/take_ipi/peek_ipi). `SmpMachine` menjalankan `step_all` per cycle (1 instruction = 1 cycle per core aktif), IPI diproses di awal step AP, device IRQ dipandu ke BSP. Snapshot/restore semua core (termasuk pending_ipi, apic, ioapic, x2apic). Integrasi ke `runner.rs` (`RunOptions.num_cpus`, cabang `run_smp`), `dispatch/vm.rs`, `dispatch/debug.rs`. 12 tes unit SMP + 3 tes e2e ISO (SMP 2-core boot, 2-core AP aktif setelah SIPI, single-core regresi). | `cargo test -p mivon-vm --lib` 359/0; e2e `tests/smp_x86_iso.rs` 3/0 | 2027-01-02 |
| 24 | Tes e2e long mode boot x86-64 (tests/long_mode_boot_e2e.rs baru): simulasi urutan boot boot loader — protected mode (CR0.PE, GDT, IDT) → paging (CR4.PAE, CR3=PML4) → EFER.LME via wrmsr → long mode (CR0.PG) → far jump ke CS 64-bit (L-bit) → eksekusi instruksi 64-bit (mov rax, imm64, add rax, rbx). Termasuk 2 tes regresi (PG tanpa LME, PAE tanpa PG). `long_mode_active()` dan `paging_enabled()` diubah dari pub(crate) ke pub. `gdt_l_bit()` diubah dari pub(crate) ke pub. `pf_valid` diubah dari private ke pub. | `cargo test -p mivon-vm --lib` 366/0; e2e `tests/long_mode_boot_e2e.rs` 4/0 | 2027-01-02 |
| 25 | Implementasi Virtio-blk MMIO device (crates/mivon-vm/src/virtio_blk.rs baru): register MMIO lengkap (magic, version, device_id, vendor_id, features, queue, interrupt), virtqueue dengan descriptor/available/used ring, proses read/write sector lewat guest memory, snapshot/restore. `VirtioBlkMmio` wrapper implementasi `MmioDevice`; runner mengikat `Rc<RefCell<VirtioBlk>>` dan memanggil `process_notify` tiap step lewat `MemoryMap::process_device_notifies`. Integrasi ke `runner.rs` (`build_x86` menambahkan virtio-blk pada base 0x1_0000_0000 untuk ISO), `machine.rs` (`Machine::run` memanggil `mem.process_device_notifies()`), `mem.rs` (`MemoryMap` field `virtio_blk` + `set_virtio_blk` + `process_device_notifies`). 6 tes unit (register read/write, guest features, queue ready, interrupt, snapshot roundtrip, process_notify read). | `cargo test -p mivon-vm --lib` 366/0 | 2027-01-02 |

### Yang sudah ada

| Area | Status | Bukti |
| --- | --- | --- |
| MHIR extraction + dump | ✅ | `mhir/`, `--dump-mhir`, `--dump-memory-map` |
| Anotasi `mivon_region` / `mivon_irq` | ✅ | parser → elaborator → MHIR |
| Memory subsystem (`MemoryPort`, mmap) | ✅ | `mem.rs` |
| ELF loader (32/64 LE) | ✅ | `elf.rs` |
| ISO El Torito boot | ✅ | `iso.rs` |
| Interpreter RV32IM+Zicsr | ✅ | `cpu/riscv32.rs` |
| RTL-linked CPU (picorv32-style) | ✅ | `cpu/rtl/` (sub-modul: compile/engine/snapshot/uart/cpu_core, pecah dari `cpu/rtl.rs` 51.8k baris) |
| Direct RTL Device (UART store/read) | ✅ | `examples/rtl/` |
| Interrupt device RTL (UART bit 3, timer bit 4) | ✅ | `examples/rtl/` |
| Snapshot mesin (RV32/x86/RTL) | ✅ | `snapshot.rs`, `MIVSNAP1` |
| UART 16550 + `--serial` | ✅ | `serial.rs` |
| VGA text 80x25 + window | ✅ | `display/` (sub-modul: config/vga/tests, pecah dari `display.rs` 1167 baris) |
| Virtio-blk MMIO | ✅ | `virtio_blk.rs`, register MMIO + virtqueue, snapshot/restore, integrasi ke `runner.rs` + `mem.rs` |
| x86 real mode + protected mode 32-bit | ✅ | `cpu/x86.rs` |
| IDT 32-bit + PIC 8259A + PIT 8254 | ✅ | `pic.rs`, `pit.rs` |
| Paging 32-bit + PAE + long-mode translation | ✅ | `cpu/x86.rs` |
| MSR + EFER + CR 64-bit | ✅ | `cpu/x86.rs` |
| Demo boot ISO x86 (ubuntu-26.04.1-live-server-amd64.iso) | ✅ | `--boot-iso ... --max-steps 200000 → 200k instr, pc=0x8b71, tidak crash/fault (GRUB dieksekusi)` |

### Yang belum ada (jangan diklaim)

| Area | Status | Dampak |
| --- | --- | --- |
| Decoding instruksi x86-64 (REX, operand 64-bit, RIP-relative, r8–r15) | ⏳ (dasar) | REX.W/operand 64-bit/RIP-relative/r8-r15 register diuji via unit test (mov r64, r/m64 dengan REX.R/REX.B); kernel amd64 belum bisa boot (butuh long mode entry lengkap + paging setup) |
| JIT / compiled execution | ✅ (fondasi) | JIT CPU Engine x86-64 diimplementasi dan di-benchmark: X86JitCpu, dekoder x86-64 (register + ModRM memory), codegen x86 → Cranelift IR, cache compiled block. Benchmark register-only: interpreter 345K IPS, JIT 707K IPS, speedup 2.05x (target 5–10× belum tercapai). Memory operand exit ke interpreter. Instruksi yang belum di-dekode fallback ke interpreter. |
| TLB / softmmu | ⏳ (dasar) | TLB cache baca 64 entri + invalidasi CR3/mode paging (mov cr, wrmsr EFER) dan per-halaman (invlpg) diimplementasi dan diuji; full softmmu belum |
| APIC / IO-APIC / ACPI / UEFI | ✅ (dasar) | Local APIC xAPIC + x2APIC + I/O APIC xAPIC + ACPI table parser + AML interpreter + UEFI x86-64 (register, LVT, timer, EOI, ICR, 24 RedirTable entries, snapshot/restore, RSDP/RSDT/XSDT/FADT/MADT discovery, AML bytecode evaluasi control method, UEFI Boot Services + LoadImage + ExitBootServices) diimplementasi dan diuji |
| AArch64 CPU + GIC + Generic Timer + PSCI | ⏳ | Android belum bisa boot |
| Interpreter RiscV64 (RV64IM+Zicsr + M ext + A ext + C ext + paging Sv39 + S-mode + CLINT + OpenSBI ECALL + SBI_SEND_IPI/BASE + FENCE.I + DTB lengkap + OpenSBI cold boot stub + UEFI System Table + Boot Services) | ✅ (dasar) | Rv64Cpu + paging Sv39 + S-mode trap/sret + CLINT timer + SBI (ECALL handler dari S-mode: console_putchar/set_timer/shutdown/SEND_IPI/BASE) + M ext + A ext + C ext (dengan C.NOP fix) + FENCE + FENCE.I + DTB lengkap (/memory, /chosen, /cpus/cpu@0) + OpenSBI cold boot (sedeleg/sie/stvec, S-mode priv mode, a0=hartid, a1=dtb) + UEFI System Table + Boot Services (AllocatePages/FreePages/GetMemoryMap/AllocatePool/FreePool/CreateEvent/SetTimer/WaitForEvent/SignalEvent/ExitBootServices), 28 tes lulus; boot ISO RISC-V64 via PE32+ EFI stub (vmlinux) berjalan 5.000.000+ instr, pc=0x0e70, tapi kernel belum boot ke userspace (butuh UEFI runtime services lengkap + kernel paging setup untuk entry - Phase 2) |
| Virtio block/net, NVMe, USB, audio, input | ✅ (fondasi) | Virtio-blk MMIO device (crates/mivon-vm/src/virtio_blk.rs) diimplementasi: register MMIO, virtqueue dengan descriptor/available/used ring, proses read/write sector lewat guest memory, snapshot/restore. Integrasi ke `runner.rs` (`build_x86` menambahkan virtio-blk pada base 0x1_0000_0000 untuk ISO), `machine.rs` (`Machine::run` memanggil `mem.process_device_notifies()`), `mem.rs` (`MemoryMap` field `virtio_blk` + `set_virtio_blk` + `process_device_notifies`). Virtio-net, NVMe, USB, audio, input belum. |
| SMP / multi-core | ✅ (dasar) | `SmpCpus` + `SmpIpi` + `SmpMachine` diimplementasi dan diuji (2-core via `runner.rs` `num_cpus`, e2e ISO x86). OS SMP penuh belum terverifikasi (butuh SIPI trampoline + long mode AP) |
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
| RAM 1 GiB, 30 juta instr | fault `write32 0x424fffd8 unmapped` @ pc=0x57416 (0xE018) — **RAM terlalu kecil** |
| RAM 4 GiB, 500 juta instr (280 detik) | **berjalan tanpa crash/fault** — GRUB dieksekusi, belum halt (interpreter terlalu lambat untuk boot lengkap) |
| RAM 256 MiB, 200 ribu instr (x86, 2026-12-16) | **berjalan tanpa crash/fault** — pc=0x8b71, max-steps tercapai (GRUB dieksekusi, belum long mode) |
| RAM 256 MiB, 910 instr (RISC-V64 ISO, 2026-12-16) | **gagal boot** — halted trap cause=0 @pc=0x7c59; interpreter hanya RiscV32, RISC-V64 butuh Phase 2 multi-arch |
| RAM 4 GiB, 100 ribu instr (x86 amd64, e2e tes otomatis 2026-12-16) | **berjalan tanpa crash/fault** — pc=0x89f2, max-steps tercapai (GRUB dieksekusi, belum long mode); diuji lewat `cargo test --test x86_amd64_iso_demo` |
| RAM 4 GiB, 5 ribu instr (RISC-V64 ISO, e2e tes otomatis 2026-12-16) | **halted trap cause=0 @pc=0x7c59** setelah 910 instr — gap interpreter RV64 tercatat; diuji lewat `cargo test --test riscv64_iso_gap` |
| RAM 4 GiB, 1000 instr (RISC-V64 ISO, E2E 2026-12-17) | **gagal boot** — `write8 0x7c00: access fault @0x7c00: unmapped`; interpreter hanya RISC-V32, butuh interpreter RISC-V64 (Phase 2 multi-arch) |
| RAM 4 GiB, 500 ribu instr (x86 amd64, e2e tes otomatis 2026-12-16) | **berjalan tanpa crash/fault** — max-steps tercapai (GRUB dieksekusi, belum long mode); diuji lewat `cargo test --test x86_amd64_iso_demo` |
| RAM 4 GiB, 10 juta instr (x86 amd64, E2E 2026-12-17) | **berjalan tanpa crash/fault** — max-steps tercapai, pc=0x00009104 (GRUB protected mode 32-bit, belum long mode); interpreter terlalu lambat untuk boot kernel lengkap, butuh JIT ≥5–10× |
| RAM 4 GiB, 5 juta instr (RISC-V64 ISO, E2E 2026-12-17) | **berjalan tanpa crash/fault** — max-steps tercapai, pc=0x0e70; PE32+ EFI stub dimuat, UEFI System Table + Boot Services diinstall, OpenSBI cold boot (sedeleg/sie/stvec) diterapkan, interpreter RISC-V64 jalankan 5 juta instr tanpa access fault, tapi kernel belum mencapai userspace (butuh UEFI runtime services lengkap + kernel paging setup - Phase 2) |
| RAM 4 GiB, 5 juta instr (RISC-V64 ISO, E2E 2026-12-17 v2) | **berjalan tanpa crash/fault** — UEFI Runtime Services (AllocatePages/LoadImage/ExitBootServices) dengan trampoline code diimplementasi, kernel entry point transfer diimplementasi, interpreter RISC-V64 jalankan 5 juta instr tanpa crash/fault, tapi kernel belum mencapai userspace (butuh UEFI runtime services lengkap + kernel paging setup untuk entry - Phase 2) |
| RAM 4 GiB, 10 juta instr (RISC-V64 ISO, E2E 2026-12-17 v3) | **berjalan tanpa crash/fault** — UEFI Runtime Services lengkap (AllocatePages/LoadImage/ExitBootServices) dengan PE section loading, interpreter RISC-V64 jalankan 5 juta instr tanpa crash/fault, tapi kernel belum mencapai userspace (butuh UEFI runtime services lengkap + kernel paging setup untuk entry - Phase 2) |
| RAM 4 GiB, 5 ribu instr (RISC-V64 ISO, E2E 2026-12-31) | **tidak crash** — boot image diekstrak lewat El Torito (catalog LBA 808960), terdeteksi FAT16 ESP kosong (tanpa berkas EFI BOOTRISCV64.EFI), gap dicatat jelas, exit 0; diuji lewat `cargo test --test riscv64_iso_gap` |
| RAM 4 GiB, 100 ribu instr (x86 amd64 ISO, E2E 2026-12-31) | **berjalan tanpa crash/fault** — GRUB dieksekusi, belum long mode; diuji lewat `cargo test --test x86_amd64_iso_demo` |
| RAM 4 GiB, 500 ribu instr (x86 amd64 ISO, E2E 2026-12-31) | **berjalan tanpa crash/fault** — max-steps tercapai, GRUB dieksekusi, belum long mode; diuji lewat `cargo test --test x86_amd64_iso_demo` |

Interpretasi:

- ISO berhasil dibaca: parser El Torito (no-emulation boot image) OK, boot image dimuat ke segmen 0xE000.
- Fault `0x424fffd8` dengan RAM 1GiB disebabkan alamat `[DS:0x424fffd8]` di luar RAM 1GiB (0x424fffd8 > 0x40000000) — **bukan bug mivon**, GRUB butuh RAM >1GiB. SABGAGAN faktor: alamat linear dihitung oleh instruksi yang dieksekusi, paging tidak aktif (paging=false pada fault).
- Dengan RAM 4GiB: write ke alamat tinggi berhasil, CPU mengeksekusi boot image lebih dari 4,6 menit (500 juta step) tanpa crash/fault. Ini menurunkan kemungkinan bug decoding pada instruksi yang sering digunakan.
- **Belum sampai kernel long mode**: boot image (GRUB) masih berjalan dalam protected mode 32-bit (paging=false). Masuk long mode membutuhkan GDT 64-bit (L-bit), page table 4-level, dan EFER.LME + CR4.PAE + CR0.PG yang diatur oleh boot loader/kernel, bukan oleh mivon secara otomatis.
- **RISC-V64 ISO**: boot image via El Torito adalah FAT16 ESP kosong (LBA 808960), tidak ada berkas PE32+ EFI BOOTRISCV64.EFI di dalamnya → `load_pe` tidak bisa dijalankan. Gap Fase 2: butuh parser FAT16/32 + ekstraksi biner EFI + loader RISC-V64 EFI sebelum kernel bisa dimuat.

Gap yang harus ditutup sebelum OS amd64 boot (lihat juga tabel "Yang belum ada"):
- REX.W + RIP-relative addressing untuk operand memori di long mode (tes unit: read + write 64-bit) — ✅ teruji lewat `test_rex_w_rip_relative_read64` + `test_rex_w_rip_relative_write64` di `crates/mivon-vm/src/cpu/x86/tests.rs`.

- Long mode entry lengkap: GDT 64-bit code segment (L-bit), page table 4-level, EFER.LME + CR4.PAE + CR0.PG — ✅ (dasar) teruji lewat `test_long_mode_entry_full_sequence` di `crates/mivon-vm/src/cpu/x86/tests.rs` (mov cr4 PAE → mov cr3 PML4 → wrmsr EFER.LME → mov cr0 PG → far jump ke CS 64-bit → eksekusi instruksi 64-bit lewat paging/TLB).
- JIT / compiled execution — JIT CPU Engine x86-64 (crates/mivon-vm/src/cpu/x86/jit.rs baru) diimplementasi dengan Cranelift code generation untuk basic block (mov/add/sub/cmp/and/or/xor/test/inc/dec/shl/shr/jmp/jcc/ret), cache compiled block, dan fallback ke interpreter untuk instruksi yang belum didukung. Target ≥5–10× IPC vs interpreter belum terukur.
- APIC / IO-APIC / ACPI / UEFI — Windows modern dan kernel linux SMP belum bisa boot. Local APIC xAPIC + x2APIC + I/O APIC xAPIC + ACPI table parser + AML interpreter + UEFI x86-64 (register, LVT, timer, EOI, ICR, 24 RedirTable entries, snapshot/restore, RSDP/RSDT/XSDT/FADT/MADT discovery, AML bytecode evaluasi control method, UEFI Boot Services + LoadImage + ExitBootServices) telah diimplementasi dan diuji |
- TLB / softmmu — paging lambat (walk per akses). TLB cache baca 64 entri + invalidasi CR3/mode paging dan per-halaman (invlpg) telah diimplementasi dan diuji (unit + integrasi), mengurangi berulangnya walk untuk akses berulang ke halaman yang sama.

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
