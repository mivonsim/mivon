# 09 — Workspace SYNTHESIS: Shell & Tata Letak

Workspace SYNTHESIS mengubah RTL menjadi representasi hardware yang siap
dianalisis dan dipersiapkan menuju implementasi fisik.

## Peran dalam platform

- Mengonsumsi **elaborated design** dari shared design model.
- Menghasilkan **netlist artifacts** (netlist, laporan timing/area/power).
- **Estimasi vs sign-off wajib dibedakan.** Angka hasil estimasi diberi label
  `EST`; hasil berbasis library/constraint diberi label `LIB`. Jangan pernah
  menampilkan estimasi seolah sudah sign-off fisik.

## Sidebar workspace: Design hierarchy

- **Lebar:** 220 px.
- **Isi:** struktur desain hasil elaborasi:
  - `▾ top` → instance/module → primitive/cell.
  - Badge: `module`, `cell`, `ff`, `latch`, `fsm`.
  - Klik node → inspector + highlight di netlist.
  - Filter nama.
  - Virtualisasi; footer `… N node lainnya`.

## Navbar SYNTHESIS (14 tombol)

```
[21 Overview] [22 Source Analysis] [23 Elaboration] [24 Design Hierarchy]
[25 Process Lowering] [26 Logic Optimization] [27 Boolean Analysis]
[28 FSM Extraction] [29 Technology Mapping] [30 Netlist Viewer]
[31 Timing Analysis] [32 Area Analysis] [33 Power Analysis] [34 Reports]
```

## Pipeline Synthesis

```
RTL SOURCE → ELABORATION → DESIGN HIERARCHY → PROCESS LOWERING
  → LOGIC OPTIMIZATION → FSM EXTRACTION → TECHNOLOGY MAPPING → NETLIST
  → TIMING / AREA / POWER → SYNTHESIS REPORT
```

Setiap tahap adalah halaman navigasi; status tahap (`done / running / pending /
stale`) ditampilkan di header pipeline dan Overview.

## Wireframe default Synthesis (Netlist Viewer)

```
┌────┬────────────────────────────────────────────────────────────────────────┐
│    │ MIVON SYNTHESIS  Overview Source Elab Hierarchy Lowering Optimize ...  │
│ ▣  ├──────────────────┬─────────────────────────────────────┬───────────────┤
│ Y  │ DESIGN HIERARCHY │ [Netlist] [timing.rpt]              │ INSPECTOR     │
│    │ [filter...]      │ ─────────────────────────────────── │ Cell: u1/nand2│
│    │ ▾ chip_top       │    clk ──▶ ┌───────┐                │ type: NAND2   │
│    │   ▾ u_cpu        │            │  u1   │──▶ n_ready     │ pins: A,B → Y │
│    │     ▸ u_alu      │   rst_n ──▶│ NAND2 │               │ fan-in: 2     │
│    │     ▸ u_reg      │            └───────┘                │ fan-out: 3    │
│    │   ▾ u_bus        │   n_ready ─▶┌───────┐               │ logic depth: 4│
│    │     • n_ready    │            │  u2   │──▶ out        │ cell delay: 0.12ns│
│    │                  │            │  DFF  │               │ critical: yes │
│    ├──────────────────┴─────────────────────────────────────┴───────────────┤
│    │ ▾ SYNTHESIS LOGS · TASKS                                               │
│    │ [Logs 8] [Tasks 1]  mapping 3/3 ...                                     │
│    ├────────────────────────────────────────────────────────────────────────┤
│    │ Build synth done · cells 24 · EST area · rev r12 · RSS 88MB · CPU 5%    │
└────┴────────────────────────────────────────────────────────────────────────┘
```

## Inspector Synthesis

Saat objek dipilih di Netlist Viewer:

- Cell properties (type, library ref, parameters).
- Input/output pins.
- Fan-in / fan-out.
- Connected nets.
- Logic depth.
- Cell delay (dengan label `EST` atau `LIB`).
- Critical path membership.
- Cell library reference.

## Bottom panel Synthesis

- **Synthesis Logs:** log tiap tahap pipeline, warning/error synth.
- **Task Queue:** job synth/formal dengan progress per tahap.

## Status bar Synthesis

`Build synth <state> · cells <N> · area <value> (EST/LIB) · rev <r> · RSS · CPU%`

## Empty states

| Kondisi | Tampilan |
|---------|----------|
| Belum compile | `Belum ada design ter-elaborasi — Compile dulu (F7)` |
| Belum synth | Tiap halaman: `Jalankan sintesis dulu` |
| Netlist kosong | Netlist Viewer: `Belum ada netlist` |
| Timing/area/power belum ada | Nilai `—`, label `EST` tidak ditampilkan |

## Status implementasi

- P3 ✅ Workspace SYNTHESIS aktif: pipeline nyata (SYN check, SIR lowering,
  optimizer, netlist generik, technology mapping fpga-x7, STA + area EST, FSM
  extraction) dikumpulkan di `SynthData` (`derive/synth.rs`). Tombol
  `Run synthesis` (F6) memicu `GuiEvent::SynthRequested`. Constraint `.mcs`
  di project dipakai bila ada; selain itu `default (10ns)` — selalu label `EST`.
  Status bar menampilkan `synth cells <N> · area <v> u (EST)`.
- Catatan jujur: Power Analysis belum memiliki model daya → nilai `—`.
  Breakdown area per module belum tersedia karena netlist hasil mapping flat.
