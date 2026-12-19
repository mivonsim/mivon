# 07 — SIMULATION 09–14: Overview s/d Time Controller

---

## 09 — Simulation Overview

**Fungsi:** status simulasi dan ringkasan project.

```
┌─ SIMULATION OVERVIEW ───────────────────┬─ INSPECTOR ────────────────────┐
│ ┌ Design ─────────┐ ┌ Simulation ──────┐│ Run: last                  │
│ │ Top module      │ │ State   IDLE     ││ T max: 1000 ns             │
│ │ Modules      3  │ │ Cycles       0   ││ duration: 0.0 ms           │
│ │ Packages     1  │ │ Sim time   0.0ms ││ signals: 12                │
│ │ Interfaces   1  │ │ Signals      12  ││ warnings: 2                │
│ └─────────────────┘ └──────────────────┘│                            │
│ ┌ Health ─────────┐ ┌ Artifact ────────┐│ [Open Waveform]            │
│ │ Diagnostics  2  │ │ Source rev  r12  ││ [Run]                      │
│ │ Assertions   4  │ │ Sim artifact STALE││                            │
│ │ Coverage   62.5%│ │ Netlist      —   ││                            │
│ └─────────────────┘ └──────────────────┘│                            │
└─────────────────────────────────────────┴────────────────────────────┘
```

- Kartu ringkasan: Design, Simulation, Health, Artifact (revision + stale).
- Tombol cepat: Compile, Run, Waveform, Report.
- Semua nilai dari state nyata; kosong → `—`.

---

## 10 — Run Control

**Fungsi:** start, stop, pause, resume, restart; mode eksekusi.

```
┌─ RUN CONTROL ───────────────────────────┬─ INSPECTOR ────────────────────┐
│ Mode: (•) Run all ( ) Run until ( ) ... │ Active run                     │
│ Until: [      ]  Duration: [   ] ns     │ mode: run-all                  │
│ [▶ Run] [⏸ Pause] [⏹ Stop] [⟲ Restart] │ max time: 1000 ns              │
│                                         │ started: 12:04:31              │
│ Breakpoints                             │ state: RUNNING                 │
│ ☑ cycle 120                             │ elapsed: 340 ns                │
│ ☑ signal ready == 1                     │ events: 1.2k                   │
│ [Add breakpoint...]                     │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

Mode (sesuai spesifikasi):

| Mode | Perilaku |
|------|----------|
| Run all | Jalankan sampai `max_time` / selesai |
| Run until | Berhenti saat kondisi/breakpoint tercapai |
| Run for duration | Jalankan `N` ns lalu berhenti |
| Single-step event | Maju satu event/delta cycle |
| Run to breakpoint | Jalankan sampai breakpoint |
| Restart from checkpoint | Pulihkan checkpoint lalu lanjut |

- Kontrol keyboard F5/F8/F9/F10 tercermin di sini.
- State tombol mengikuti `is_running`/`is_paused`.

---

## 11 — Testbench

**Fungsi:** pengaturan dan eksekusi testbench.

```
┌─ TESTBENCH ─────────────────────────────┬─ INSPECTOR ────────────────────┐
│ Top testbench: [tb_chip        ▾]       │ Testbench: tb_chip             │
│ Max time: [1000] ns   Top module: auto  │ file: tb/tb_chip.sv            │
│ [Compile] [Run] [Restart]               │ timescale: 1ns/1ps             │
│                                         │ tests: 2                       │
│ Test list                               │ tasks: clk_gen, stimulus       │
│ ▸ tb_chip                               │ status: ready                  │
│   • test_reset         PASS             │                                │
│   • test_transfer      FAIL             │ [Open source]                  │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Pilihan testbench/top module dari daftar module nyata.
- Konfigurasi `max_time`, top module, seed/plusargs (bila didukung).
- Daftar test/task yang terdeteksi di testbench + status hasil run terakhir.
- Tombol menjalankan job lewat Task Queue.

---

## 12 — Waveform

**Fungsi:** viewer waveform digital.

```
┌─ WAVEFORM ──────────────────────────────┬─ INSPECTOR ────────────────────┐
│ [zoom − +] [fit] [cursor A] [cursor B]  │ Signal: data[7:0]              │
│ [search signal...]                      │ width: 8                       │
│ Time   0    10   20   30   40   50      │ transitions: 14                │
│ clk   ┌┐┌┐┌┐┌┐┌┐┌┐┌┐┌┐┌┐┌┐┌┐┌┐          │ last value: 0x1F               │
│ rst_n ─────────┐┌──────────────          │ cursor A: 20 ns → 0x0A         │
│ ready ──┐┌─────┐┌──────────────          │ cursor B: 40 ns → 0x1F         │
│ data  ═╦═╦══╦══╦═╦═╦══╦═╦═╦══╦═           │ Δ: 20 ns                       │
│ ─────────────────────────────────────── │                                │
│ Cursor A: 20 ns | Cursor B: 40 ns | Δ20 │ [Add cursor] [Export CSV]      │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Sumbu waktu dengan ruler + zoom; nilai sinyal per segmen.
- Sinyal 1-bit digambar transisi high/low; bus digambar kotak + nilai hex.
- Cursor A/B, delta, pan/scroll horizontal, fit-to-window.
- Search signal / transition.
- Klik segmen → inspector nilai pada waktu tersebut.
- Dibatasi jumlah sinyal tampil (mis. 20–50 baris) + virtualisasi.
- Empty state: `Tidak ada waveform — jalankan simulasi (F5)`.

---

## 13 — Signal Browser

**Fungsi:** eksplorasi signal dan hierarchy.

```
┌─ SIGNAL BROWSER ────────────────────────┬─ INSPECTOR ────────────────────┐
│ [filter...] [All] [In] [Out] [Reg] [Clk]│ Signal: ready                  │
├─────────────────────────────────────────┤ path: tb_chip.u_dut.ready      │
│ Name        Path              W  Kind   │ width: 1 · kind: output        │
│ clk         tb.u_dut.clk      1  input  │ driver: chip_top               │
│ rst_n       tb.u_dut.rst_n    1  input  │ fanout: 2                      │
│ ready       tb.u_dut.ready    1  output │ clock domain: clk              │
│ data[7:0]   tb.u_dut.data     8  reg    │ reset dep: yes                 │
│ state[1:0]  tb.u_dut.state    2  reg    │ activity: 42%                  │
│                                         │ events: 18                     │
│                                         │ [Add to Waveform] [Find refs]  │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Tabel: nama, hierarchy path, width, kind, driver, fanout, clock domain,
  reset dependency, activity level, event count.
- Filter teks + filter kategori.
- Klik baris → inspector detail; tombol tambah ke waveform.
- Virtualisasi list; hanya baris viewport yang dirender.
- Data nyata dari compile info + waveform.

---

## 14 — Time Controller

**Fungsi:** timeline, timestamp, time precision.

```
┌─ TIME CONTROLLER ───────────────────────┬─ INSPECTOR ────────────────────┐
│ Current time: 340 ns                    │ Precision: 1 ns / 1 ps         │
│ Timeline  [────────●──────────────]     │ Start: 0 ns                    │
│ A: 20 ns  B: 40 ns  Δ: 20 ns            │ End: 1000 ns                   │
│ [Set A] [Set B] [Jump to...]            │ Current: 340 ns                │
│                                         │ ΔA-B: 20 ns                    │
│ Time precision: 1ns / 1ps               │                                │
│ Jump to timestamp: [ 340 ] ns [Go]      │ [Jump to failure]              │
│ Checkpoints: 0 · 100 · 200 · 300 ...    │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Slider/scrubber timeline yang menggerakkan posisi waktu viewer waveform.
- Input timestamp + Go; preset checkpoint.
- Menampilkan time precision dari source/timescale.
- Tombol `Jump to failure` menuju timestamp kegagalan assertion/error.
- Semua nilai dari `trace_t_max`, cursor, dan state simulasi nyata.

## Status implementasi

- P2 ✅ 09 Overview, 10 Run Control (mode jujur + breakpoints), 11 Testbench, 12 Waveform (mini-trace, zoom, cursor A/B), 13 Signal Browser, 14 Time Controller (timeline, checkpoint, precision).
