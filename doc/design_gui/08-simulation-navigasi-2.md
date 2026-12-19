# 08 — SIMULATION 15–20: Event, Process, Assertion, Coverage, Replay, Reports

---

## 15 — Event Inspector

**Fungsi:** pemeriksaan event scheduling.

```
┌─ EVENT INSPECTOR ───────────────────────┬─ INSPECTOR ────────────────────┐
│ [filter...] [All] [Eval] [Assign] [Edge]│ Event #128                     │
├─────────────────────────────────────────┤ time: 340 ns · delta: 2        │
│ T(ns)  Δ  Kind    Target        Detail  │ kind: signal-change            │
│ 330    0  edge    clk ↑         posedge │ signal: ready                  │
│ 330    1  eval    always_ff     ...     │ old: 0 → new: 1                │
│ 340    0  assign  ready         0 → 1   │ process: always_ff @(posedge)  │
│ 340    1  eval    always_comb   ...     │ triggered by: clk posedge      │
│ 340    2  event   assert p_ok   pass    │                                │
│                                         │ [Show in Waveform]             │
│                                         │ [Jump to time]                 │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Tabel event dari event trace simulator: waktu, delta cycle, jenis
  (edge/eval/assign/assert/fork), target, detail.
- Filter jenis + teks; urut waktu.
- Klik event → inspector detail + sinkronisasi cursor waveform.
- Virtualisasi list event.

---

## 16 — Process Monitor

**Fungsi:** monitoring `always`, `initial`, `fork`, process.

```
┌─ PROCESS MONITOR ───────────────────────┬─ INSPECTOR ────────────────────┐
│ [filter...] [All] [Always] [Initial]    │ Process: always_ff @(posedge clk)│
├─────────────────────────────────────────┤ file: rtl/cpu.sv:18            │
│ Name                 Kind    State  Evts│ state: waiting                 │
│ always_ff@posedge    always  wait    42 │ triggers: clk, rst_n           │
│ always_comb          always  wait    88 │ evaluations: 88                │
│ initial stimulus     initial done     1 │ assignments: 12                │
│ fork_0.0             fork    done     4 │ blocked on: posedge clk        │
│ fork_0.1             fork    done     4 │                                │
│                                         │ [Open source]                  │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Daftar process nyata: nama, jenis, state (`running/waiting/done`),
  jumlah evaluasi/event.
- Klik → inspector: lokasi source, sensitivity list, statistik.
- Ringkasan jumlah process aktif/idle di header.

---

## 17 — Assertion Monitor

**Fungsi:** SVA dan assertion results.

```
┌─ ASSERTION MONITOR ─────────────────────┬─ INSPECTOR ────────────────────┐
│ Summary: 3 pass · 1 fail · 0 vacuous    │ Assertion: p_ready_stable      │
├─────────────────────────────────────────┤ file: tb/tb_chip.sv:42         │
│ Location          Pass  Fail  Status    │ pass: 3 · fail: 1              │
│ tb:42:5           3     1     FAIL      │ last failure: 340 ns           │
│ tb:55:3           2     0     PASS      │ message: "ready must stay 1"   │
│ tb:61:1           1     0     PASS      │ [Jump to time] [Open source]   │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Tabel assertion: lokasi, jumlah pass/fail, status.
- Klik baris → inspector detail + tombol lompat ke waktu gagal.
- Empty state: `Tidak ada assertion — jalankan simulasi`.

---

## 18 — Coverage

**Fungsi:** functional dan code coverage.

```
┌─ COVERAGE ──────────────────────────────┬─ INSPECTOR ────────────────────┐
│ Line 62.5%  Branch 50.0%  Toggle 75.0%  │ Bin: Line                     │
│ FSM 40.0%   Functional 2/4              │ covered: 5 · total: 8          │
├─────────────────────────────────────────┤ status: Uncovered             │
│ Bin Name       Type        Cov/Total    │ hit count: 5                   │
│ Line           Line         5/8         │ [Filter signals in bin]        │
│ Toggle         Toggle       6/8         │                                │
│ Branch         Branch       3/6         │                                │
│ FSM            FSM          2/5         │                                │
│ cg_ops         Functional   4/4         │                                │
│ cg_ctrl        Functional   0/2         │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Ringkasan persentase per kategori + tabel bin.
- Klik bin → inspector detail + daftar item belum ter-cover (bila tersedia).
- Semua dari `CoverageInfo` nyata; tanpa data → `—`.

---

## 19 — Replay Studio

**Fungsi:** rekaman dan playback simulasi (bukan video — data event/state).

```
┌─ REPLAY STUDIO ─────────────────────────┬─ INSPECTOR ────────────────────┐
│ Recording: [sim-2026-12-19-01 ▾]        │ Recording                      │
│ [⏮] [◀ step] [▶ play] [step ▶] [⏭]     │ events: 4.2k                   │
│ Timeline [──────●────────────] 340/1000 │ snapshots: 120                 │
│                                         │ checkpoints: 10                │
│ Event list at t=340                     │ source rev: r12                │
│ 340.0 clk ↑                             │ sim config: T=1000 top=auto    │
│ 340.0 eval always_ff                    │                                │
│ 340.0 ready 0→1                         │ [Compare with...]              │
│                                         │ [Jump to failure]              │
└─────────────────────────────────────────┴────────────────────────────────┘
```

Alur data (sesuai spesifikasi):

```
RTL SOURCE → COMPILE → ELABORATION → SIMULATION ENGINE
   ├─▶ EVENT TRACE
   ├─▶ SIGNAL SNAPSHOT
   └─▶ PROCESS STATE
        ↓
   REPLAY RECORDING → REPLAY STUDIO
```

Fitur:

- Record simulation session (otomatis saat run, tersimpan sebagai artifact).
- Timeline scrubbing; step forward/backward; event-by-event playback.
- Rekonstruksi state sinyal pada posisi timeline.
- Checkpoint restoration.
- Bandingkan dua rekaman.
- Jump to failure timestamp.

Prinsip: data rekaman berasal dari event & state simulator; setiap posisi
timeline dapat diinspeksi nilai sinyalnya. Tanpa rekaman → empty state.

---

## 20 — Simulation Reports

**Fungsi:** hasil simulasi, error, statistik.

```
┌─ SIMULATION REPORTS ────────────────────┬─ INSPECTOR ────────────────────┐
│ Run: sim-01 · rev r12 · 2026-12-19      │ Report                         │
│ [Export] [Copy summary]                 │ status: completed              │
├─────────────────────────────────────────┤ cycles: 100 · events: 1.2k     │
│ Summary                                 │ sim time: 1000 ns (0.001 ms)   │
│   status: completed · cycles: 100       │ assertions: 3 pass / 1 fail    │
│   events: 1200 · signals: 12            │ coverage line: 62.5%           │
│ Errors                                  │ warnings: 2                    │
│   ERR  tb:42:5 assertion p_ready_stable │                                │
│ Warnings                                │                                │
│   WARN cpu.sv:42 unused dbg_unused      │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Ringkasan run terakhir: status, cycles, events, sim time, assertion, coverage.
- Daftar error/warning dari diagnostik & assertion.
- Export laporan (teks) — tombol `Export sim_report.txt` (lihat Status implementasi).
- Tanpa run → `Belum ada laporan simulasi`.

## Status implementasi

- P2 ✅ 15 Event Inspector, 16 Process Monitor (dari IR process), 17 Assertion Monitor, 18 Coverage, 19 Replay Studio (snapshot rekonstruksi, step timeline, compare, catatan failure jujur), 20 Simulation Reports (export `sim_report.txt`).
