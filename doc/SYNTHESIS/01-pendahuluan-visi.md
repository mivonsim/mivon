# 1. Pendahuluan & Visi

Mivon saat ini adalah **simulator RTL** yang lengkap: preprocessor → lexer → parser → AST → elaborator (`IrDesign`) → engine simulasi → VCD/FST. AUDIT.md mencatat dua celah strategis yang desain ini jawab:

- **COMP-10** — *Tidak ada gate-level optimization* (High)
- **ENT-33** — *No integration with synthesis tools (DC, Genus, Yosys)* (Critical)

**Visi:** Mivon bertransformasi dari *simulator* menjadi **hardware compiler lengkap**: source HDL → elaboration → synthesis → technology mapping → timing/area → netlist. Flow end-to-end ala Vivado:

```text
RTL (.sv/.svh/.mv)
   │  mivon synth
   ▼
SIR (node-based) ──► optimizer passes ──► technology mapping (mivon-tech)
   │
   ▼
Netlist gate-level (mapped)             ──► laporan utilisasi (LUT/FF/BRAM/DSP)
   │  mivon mimpl
   ▼
Place & Route (FPGA grid)               ──► laporan util pasca-P&R
   │  mivon msta
   ▼
STA (setup/hold, WNS/TNS)               ──► laporan timing + critical path
   │
   ▼
Netlist + SDF ──► gate-level simulation (mesin sim Mivon sendiri!)
   └──► equivalence check RTL ↔ netlist (Z3 via mivon-formal)
```

Tiga prinsip desain:

| # | Prinsip | Arti |
|---|---------|------|
| 1 | **Reuse, bukan tulis ulang** | Elaborator sudah menghasilkan `IrDesign` ter-flatten dengan clock/reset/width/signed final. Synthesis berjalan DI ATAS `IrDesign`. |
| 2 | **SIR node-based** | Synthesis IR adalah **graf nilai node** (`AND/OR/ADD/MUX/REGISTER`), BUKAN pohon statement (`always_ff`/`if`). Jangan pertahankan bentuk AST/Verilog terlalu lama. |
| 3 | **Pass manager, bukan pipeline hardcode** | Optimasi/mapping adalah kumpulan pass terdaftar (`SynthPass`) yang bisa dikomposisi via preset — bukan satu fungsi raksasa. |
| 4 | **Device abstraction** | Satu flow, banyak back-end: **Generic / FPGA / ASIC / Custom**. Tidak ada logika device di dalam core. |
| 5 | **Hasil selalu bisa diverifikasi** | Netlist harus bisa (a) disimulasikan engine Mivon, (b) dicek setara dengan RTL via Z3, (c) dilaporkan utilisasi & timing ala Vivado. |
