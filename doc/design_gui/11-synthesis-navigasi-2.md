# 11 — SYNTHESIS 28–34: FSM s/d Reports

---

## 28 — FSM Extraction

**Fungsi:** identifikasi dan ekstraksi FSM.

```
┌─ FSM EXTRACTION ────────────────────────┬─ INSPECTOR ────────────────────┐
│ FSMs: 1 · States: 4 · Transitions: 6    │ FSM: state_reg (cpu_core)      │
├─────────────────────────────────────────┤ state signal: state[1:0]       │
│ ▾ state_reg (cpu_core)                  │ states: IDLE, FETCH, EXEC, DONE│
│   IDLE  ──start──▶ FETCH                │ encoding: 2-bit binary         │
│   FETCH ──done───▶ EXEC                 │ transitions: 6                 │
│   EXEC  ──done───▶ DONE                 │ reset state: IDLE              │
│   DONE  ──ack────▶ IDLE                 │ unreachable: 0                 │
│   EXEC  ──err────▶ IDLE                 │ [Show state table]             │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Daftar FSM hasil `extract_fsms`, state dan transisi (from → to, condition).
- Inspector: nama FSM, sinyal state, encoding, reset state, state unreachable.
- Data nyata dari `mivon_synth::fsm`; tanpa FSM → `Tidak ada FSM terdeteksi`.

---

## 29 — Technology Mapping

**Fungsi:** mapping ke target cell library.

```
┌─ TECHNOLOGY MAPPING ────────────────────┬─ INSPECTOR ────────────────────┐
│ Target library: [default      ▾]        │ Mapping summary                │
│ [Map] [Remap]                           │ library: default               │
├─────────────────────────────────────────┤ total cells: 24                │
│ Cell type    Count   Area     Delay     │   NAND2  8  NOR2  4  INV  6    │
│ NAND2          8     1.0u    0.10ns     │   DFF    4  MUX2  2            │
│ NOR2           4     1.0u    0.10ns     │ unmapped: 0                    │
│ INV            6     0.5u    0.05ns     │ area total: 16.0u (EST)        │
│ DFF            4     4.0u    0.30ns     │ delay max: 0.42ns (EST)        │
│ MUX2           2     1.5u    0.15ns     │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Pilihan cell library (bila library tersedia; jika tidak, hanya default).
- Tabel cell type → jumlah, area, delay.
- Label `EST` untuk angka estimasi; `LIB` untuk angka dari library.

---

## 30 — Netlist Viewer

**Fungsi:** visualisasi gate-level netlist.

```
┌─ NETLIST VIEWER ────────────────────────┬─ INSPECTOR ────────────────────┐
│ [search cell/net...] [Zoom − +] [Fit]   │ Cell: u1/nand2                 │
│ Layout: [Schematic ▾] [Table]           │ type: NAND2 · lib: default     │
├─────────────────────────────────────────┤ pins: A, B → Y                 │
│   clk ──▶ ┌───────┐                     │ fan-in: 2 · fan-out: 3         │
│           │  u1   │──▶ n_ready          │ nets: clk, rst_n, n_ready      │
│   rst_n ─▶│ NAND2 │                     │ logic depth: 4                 │
│           └───────┘                     │ cell delay: 0.10ns (EST)       │
│   n_ready ─▶┌───────┐                   │ critical path: yes             │
│             │  u2   │──▶ out            │                                │
│             │  DFF  │                   │ [Highlight path] [Go to RTL]   │
└─────────────┴───────┴───────────────────┴────────────────────────────────┘
```

- Mode **Schematic** (node + edge) dan **Table** (daftar cell + koneksi).
- Klik cell → inspector properti lengkap (cell, pins, fan-in/out, nets,
  logic depth, delay, critical path membership, library ref).
- Highlight critical path / net terhubung.
- Virtualisasi; tanpa netlist → empty state.

---

## 31 — Timing Analysis

**Fungsi:** analisis timing dan critical path.

```
┌─ TIMING ANALYSIS ───────────────────────┬─ INSPECTOR ────────────────────┐
│ Mode: [EST]  Constraint: [—]            │ Critical path                  │
├─────────────────────────────────────────┤ start: clk (launch)            │
│ Critical path                           │ end: out (capture)             │
│ clk → u1(NAND2) → u2(DFF) → out         │ cells: 4 · nets: 5             │
│ Path delay: 0.42 ns (EST)               │ delay: 0.42 ns (EST)           │
│                                         │ slack: —                       │
│ Paths                                   │ constraint: belum ada          │
│ Path            Delay    Slack  Status  │                                │
│ clk→out         0.42ns   —      EST     │ [Show path in netlist]         │
│ clk→n_ready     0.31ns   —      EST     │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Ringkasan critical path + tabel path.
- **Label sumber wajib**: `EST` (estimasi dari delay model) vs `LIB`
  (berbasis library + constraint). Tanpa constraint, slack = `—`.
- Klik path → highlight di netlist.

---

## 32 — Area Analysis

**Fungsi:** estimasi penggunaan area.

```
┌─ AREA ANALYSIS ─────────────────────────┬─ INSPECTOR ────────────────────┐
│ Mode: [EST]  Total: 16.0 u             │ Breakdown by module            │
├─────────────────────────────────────────┤ u_cpu: 9.0u (56%)              │
│ Category    Cells   Area     Share      │ u_bus: 7.0u (44%)              │
│ Logic         18     10.0u    62%       │                                │
│ Sequential     6      6.0u    38%       │                                │
│ Total         24     16.0u   100%       │                                │
│                                         │                                │
│ By module                               │                                │
│ u_cpu          12      9.0u             │                                │
│ u_bus          12      7.0u             │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Estimasi area total, breakdown logika vs sekuensial, dan per module.
- Selalu label `EST` bila berbasis model, `LIB` bila berbasis library.

---

## 33 — Power Analysis

**Fungsi:** estimasi konsumsi daya.

```
┌─ POWER ANALYSIS ────────────────────────┬─ INSPECTOR ────────────────────┐
│ Mode: [EST]  Activity source: simulation│ Power estimate                 │
├─────────────────────────────────────────┤ switching: 0.42 mW             │
│ Component   Power      Share            │ leakage: 0.08 mW               │
│ Switching   0.42 mW     78%             │ total: 0.50 mW (EST)           │
│ Leakage     0.08 mW     15%             │ activity: dari waveform sim    │
│ Clock       0.04 mW      7%             │ clock freq: 100 MHz            │
│ Total       0.54 mW    100%             │                                │
│                                         │ [Recompute with sim]           │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Breakdown switching/leakage/clock + total.
- Label `EST`; bila activity berasal dari simulasi nyata, tampilkan sumbernya.
- Tanpa data → `—`.

---

## 34 — Synthesis Reports

**Fungsi:** laporan dan hasil synthesis.

```
┌─ SYNTHESIS REPORTS ─────────────────────┬─ INSPECTOR ────────────────────┐
│ Run: synth-01 · rev r12 · library default│ Report                         │
│ [Export] [Copy summary]                 │ status: done                   │
├─────────────────────────────────────────┤ cells: 24 · FFs: 8 · FSM: 1    │
│ Summary                                 │ area: 16.0u (EST)              │
│   status: done · cells: 24              │ delay: 0.42ns (EST)            │
│   FFs: 8 · latches: 0 · FSM: 1          │ power: 0.54mW (EST)            │
│   area: 16.0u (EST)                     │ warnings: 1                    │
│   delay: 0.42ns (EST)                   │                                │
│   power: 0.54mW (EST)                   │                                │
│ Warnings                                │                                │
│   WARN cell library default (tanpa LIB) │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Ringkasan hasil synthesis + semua metrik dengan label `EST/LIB`.
- Daftar warning/error synthesis.
- Export laporan — tombol `Export synth_report.txt` (lihat Status implementasi).

## Status implementasi

- P3 ✅ 28 FSM Extraction (states/transisi/output Mealy-Moore dari
  `extract_fsms`), 29 Technology Mapping (tipe sel, count, area, delay EST,
  skipped), 30 Netlist Viewer (mode Schematic/Table, net list, inspector sel
  lengkap dengan delay EST + critical path), 31 Timing Analysis (WNS/TNS,
  critical path, endpoints, constraint default/.mcs, label EST),
  32 Area Analysis (logic vs sequential + per tipe sel, label EST),
  33 Power Analysis (`—`, belum ada model daya), 34 Synthesis Reports
  (summary, warning, export `synth_report.txt`).
