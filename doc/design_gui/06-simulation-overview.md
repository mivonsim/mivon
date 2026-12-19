# 06 — Workspace SIMULATION: Shell & Tata Letak

Workspace SIMULATION adalah pusat menjalankan dan menganalisis perilaku desain
RTL — bukan hanya tombol Run.

## Peran dalam platform

- Mengonsumsi **elaborated design** dari shared design model.
- Menghasilkan **simulation artifacts**: event trace, signal snapshot,
  process state, waveform, coverage, assertion results.
- Semua data berasal dari engine simulator (nyata), termasuk untuk Replay.

## Sidebar workspace: Signal hierarchy

- **Lebar:** 220 px.
- **Isi:** pohon hierarchy sinyal hasil elaborasi/simulasi:
  - `▾ top` → instance/module → signal.
  - Badge tipe sinyal: `clk`, `rst`, `in`, `out`, `reg`, `wire`.
  - Checkbox/tombol `+` untuk menambahkan sinyal ke waveform.
  - Filter nama sinyal.
  - Dibatasi + virtualisasi; footer `… N sinyal lainnya`.
- **Bawah sidebar:** daftar sinyal yang sedang ditampilkan di waveform.

## Navbar SIMULATION (12 tombol)

```
[09 Overview] [10 Run Control] [11 Testbench] [12 Waveform]
[13 Signal Browser] [14 Time Controller] [15 Event Inspector] [16 Process Monitor]
[17 Assertion Monitor] [18 Coverage] [19 Replay Studio] [20 Reports]
```

## Wireframe default Simulation (Waveform)

```
┌────┬────────────────────────────────────────────────────────────────────────┐
│    │ MIVON SIMULATION  Overview Run Testbench Waveform Signals Time ...     │
│ ▣  ├──────────────────┬─────────────────────────────────────┬───────────────┤
│ S  │ SIGNAL HIERARCHY │ [Waveform] [tb_chip.sv]             │ INSPECTOR     │
│    │ [filter...]      │ ─────────────────────────────────── │ Signal: clk   │
│    │ ▾ tb_chip        │ Time  0    10   20   30   40   50   │ width: 1      │
│    │   ▾ u_dut        │ clk   ┌┐┌┐┌┐┌┐┌┐┌┐┌┐┌┐┌┐┌┐┌┐┌┐  │ kind: input   │
│    │     + clk        │ rst_n ──────────┐┌────────────────  │ value: 1      │
│    │     + rst_n      │ ready ──┐┌──────┐┌───────────────   │ period: 10 ns │
│    │     + ready      │ data  ══╦═╦══╦══╦═╦═╦══╦═╦═╦══╦═    │ freq: 100 MHz │
│    │     + state      │ count 0  1  2  3  4  5  6  7  8    │ fanout: 7     │
│    │   ▸ u_bus        │                                     │               │
│    ├──────────────────┴─────────────────────────────────────┴───────────────┤
│    │ ▾ SIMULATION LOGS · TASKS                                              │
│    │ [Logs 12] [Tasks 1]  ▶ running sim T=100 ...                            │
│    ├────────────────────────────────────────────────────────────────────────┤
│    │ SystemVerilog · Build sim 12% · T=100ns · 420 events · RSS 82MB · CPU 7%│
└────┴────────────────────────────────────────────────────────────────────────┘
```

## Tab dalam canvas Simulation

- `Waveform` (default) — lihat 07/08.
- `Testbench` — file testbench aktif.
- `Replay` — hasil rekaman sesi.
- `Report` — laporan simulasi.

## Inspector Simulation

- Properti objek terpilih: signal (nama, width, kind, value, driver, fanout,
  clock domain, reset dependency, activity, event count), event, process,
  assertion, atau coverage bin.
- Tombol kontekstual: `Add to Waveform`, `Remove`, `Go to driver`,
  `Jump to time`.

## Bottom panel Simulation

- **Simulation Logs:** output `$display`, `$info`, error runtime, event
  penting; monospace; filter level.
- **Task Queue:** job compile/sim/formal dengan status dan progress.

## Status bar Simulation

`T=<time> · <cycles> cycles · <events> events · sim state (IDLE/RUNNING/PAUSED) ·
RSS · CPU%`

## Empty states

| Kondisi | Tampilan |
|---------|----------|
| Belum compile | Canvas: `Belum ada design — Compile dulu (F7)` |
| Belum simulasi | Waveform: `Tidak ada waveform — jalankan simulasi (F5)` |
| Simulasi gagal | Banner `ERR` + log error di bottom panel |
| Replay belum ada | Replay Studio: `Belum ada rekaman sesi` |

## Status implementasi

- P2 ✅ Workspace SIMULATION aktif: sidebar signal hierarchy, 12 halaman, inspector, bottom logs/tasks, statusbar time/cycles/events.
