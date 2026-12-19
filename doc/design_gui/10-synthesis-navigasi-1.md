# 10 — SYNTHESIS 21–27: Overview s/d Boolean Analysis

---

## 21 — Synthesis Overview

**Fungsi:** ringkasan synthesis pipeline.

```
┌─ SYNTHESIS OVERVIEW ────────────────────┬─ INSPECTOR ────────────────────┐
│ Pipeline                               │ Pipeline status                │
│ 22 Source       done                    │ source rev: r12                │
│ 23 Elaboration  done                    │ netlist rev: r12               │
│ 24 Hierarchy    done                    │ stale: no                      │
│ 25 Lowering     done                    │ cells: 24 · FFs: 8 · FSMs: 1   │
│ 26 Optimize     done                    │ target library: default        │
│ 27 Boolean      done                    │ [Run synthesis] [Cancel]       │
│ 28 FSM          done                    │                                │
│ 29 Mapping      done                    │                                │
│ 30 Netlist      ready                   │                                │
│ 31 Timing       EST · 32 Area EST       │                                │
│ 33 Power        EST                     │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Status tiap tahap: `pending / running / done / failed / stale`.
- Ringkasan artifact: jumlah cell, FF, FSM, target library, status stale.
- Tombol Run synthesis.

---

## 22 — Source Analysis

**Fungsi:** analisis RTL sebelum synthesis.

```
┌─ SOURCE ANALYSIS ───────────────────────┬─ INSPECTOR ────────────────────┐
│ Files: 3 · Modules: 3 · Lines: 284      │ Finding: unsupported-construct │
├─────────────────────────────────────────┤ file: rtl/cpu.sv:55            │
│ Check                         Status    │ construct: dynamic array       │
│ Constructs supported          ✓         │ suggestion: fixed size         │
│ Unsynth constructs            ! 1       │                                │
│ Latch inference               ✓ 0       │ [Go to source]                 │
│ Multiple drivers              ✓ 0       │                                │
│ Unresolved parameters         ✓ 0       │                                │
│ Combinational loops           ✓ 0       │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Ringkasan hasil SYN check / analisis sumber: construct yang didukung/tidak,
  latch, multiple driver, parameter unresolved, comb loop.
- Klik temuan → inspector + lompat ke source.

---

## 23 — Elaboration

**Fungsi:** elaborasi parameter dan hierarchy.

```
┌─ ELABORATION ───────────────────────────┬─ INSPECTOR ────────────────────┐
│ Top: chip_top    Params: 4 resolved     │ Instance: u_cpu                │
├─────────────────────────────────────────┤ module: cpu_core               │
│ Instance        Module       Params     │ param WIDTH: 32 (override)     │
│ u_cpu           cpu_core     WIDTH=32   │ ports: 4                       │
│ u_bus           bus          ADDR_W=8   │ elaborated signals: 18         │
│ tb_chip         tb_chip      —          │ source: rtl/cpu.sv:10          │
│                                         │                                │
│ Parameter table                         │                                │
│ name       value   source               │                                │
│ WIDTH      32      override             │                                │
│ DEPTH      16      default              │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Daftar instance hasil elaborasi + nilai parameter ter-resolve + asal
  (default/override).
- Klik instance → inspector detail.
- Data dari `IrDesign` nyata.

---

## 24 — Design Hierarchy

**Fungsi:** struktur keseluruhan desain.

```
┌─ DESIGN HIERARCHY ──────────────────────┬─ INSPECTOR ────────────────────┐
│ [filter...] [Expand all] [Collapse]     │ Node: chip_top.u_cpu           │
├─────────────────────────────────────────┤ type: module                   │
│ ▾ chip_top (module)                     │ children: 2 (u_alu, u_reg)     │
│   ▾ u_cpu : cpu_core                    │ signals: 18 · ports: 4         │
│     ▸ u_alu : alu                       │ cells (synth): 12              │
│     ▸ u_reg : regfile                   │ source: rtl/cpu.sv:10          │
│   ▾ u_bus : bus                         │                                │
│     • n_ready                           │ [Open source] [Show netlist]   │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Tree penuh module/instance/signal/primitive, inden 16 px.
- Expand/collapse per node, filter, virtualisasi.
- Klik → inspector; klik dua kali → source atau netlist.

---

## 25 — Process Lowering

**Fungsi:** konversi behavioral process.

```
┌─ PROCESS LOWERING ──────────────────────┬─ INSPECTOR ────────────────────┐
│ Process                Kind      Lowered│ Process: always_ff @(posedge)  │
├─────────────────────────────────────────┤ file: rtl/cpu.sv:18            │
│ always_ff @(posedge clk)  always_ff  ✓  │ → 4 DFF + 2 MUX2               │
│ always_comb               always    ✓  │ clocks: clk                    │
│ initial                   initial   ✓  │ reset: rst_n (async)           │
│ fork                      fork      !  │ enable: en                     │
│                                         │                                │
│                                         │ [Show generated cells]         │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Daftar process RTL dan status lowering ke elemen hardware (FF/latch/mux/
  logic).
- Klik process → inspector ringkasan lowering + sel hasil.

---

## 26 — Logic Optimization

**Fungsi:** optimasi logika.

```
┌─ LOGIC OPTIMIZATION ────────────────────┬─ INSPECTOR ────────────────────┐
│ Before: 32 gates · 12 nets              │ Optimization result            │
│ After:  24 gates · 9 nets               │ pass: constant folding, DCE    │
│ [Run optimization] [Compare]            │ removed: 8 gates               │
├─────────────────────────────────────────┤ shared: 2 subexpr              │
│ Pass                 Change             │ source: synth log              │
│ Constant folding     -3 gates           │                                │
│ Dead code elimination -4 gates          │                                │
│ Common subexpr       -1 gate            │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Ringkasan sebelum/sesudah: jumlah gate/net, pass yang dijalankan dan
  kontribusinya.
- Tombol bandingkan bila tersedia data before/after.

---

## 27 — Boolean Analysis

**Fungsi:** analisis ekspresi Boolean.

```
┌─ BOOLEAN ANALYSIS ──────────────────────┬─ INSPECTOR ────────────────────┐
│ [filter net...]                         │ Net: n_ready                   │
├─────────────────────────────────────────┤ expr: (a & b) | c              │
│ Net          Expr               Depth   │ literals: 3                    │
│ n_ready      (a & b) | c        2       │ depth: 2                       │
│ n_valid      a & ~b             1       │ sop: a·b + c                   │
│ n_sel        (sel0 ? a : b)     1       │ simplifiable: no               │
│                                         │                                │
│                                         │ [Show truth table]             │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Tabel net: ekspresi Boolean, jumlah literal, logic depth.
- Inspector: bentuk SOP/simplifikasi bila tersedia, truth table (untuk input
  kecil).
- Bila analisis belum dijalankan → empty state.

## Status implementasi

- P3 ✅ 21 Synthesis Overview (status pipeline + summary + artifact/stale),
  22 Source Analysis (temuan SYN check + skor per module), 23 Elaboration
  (instance + parameter ter-resolve), 24 Design Hierarchy (tree module/instance/
  signal, collapse/expand), 25 Process Lowering (jenis process + clock/reset +
  status lowered/skip), 26 Logic Optimization (pass SIR before/after/rewrite +
  skipped), 27 Boolean Analysis (net, ekspresi Boolean, literal, depth).
