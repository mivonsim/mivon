# 12 — Workspace VM: Shell & Tata Letak

Workspace VM menjalankan virtual machine berdasarkan hasil desain RTL — bukan
VM biasa yang sekadar menjalankan binary, tetapi terhubung dengan model
hardware yang dihasilkan dari RTL.

## Peran dalam platform

- Mengonsumsi **hardware model** atau hasil lowering yang kompatibel
  (bukan langsung netlist synthesis tanpa adapter).
- Kontrak hardware model harus jelas: clock, reset, memory, bus, interrupt,
  device behavior.
- Menghasilkan **runtime artifacts**: log runtime, snapshot, laporan.

## Arsitektur VM

```
RTL DESIGN → RTL ELABORATION → HARDWARE MODEL
  ├─▶ CPU MODEL      ┐
  └─▶ DEVICE MODEL   ┘ → INTERCONNECT → MEMORY SYSTEM → VM ENGINE
                                                       ├─▶ FIRMWARE
                                                       ├─▶ OS
                                                       └─▶ RUNTIME DEBUG
```

## Mode eksekusi & kontrak akurasi

| Mode | Fidelity | Kontrak akurasi |
|------|----------|-----------------|
| RTL-Accurate | Setara model RTL | Cycle-accurate terhadap elaborated RTL |
| Functional | Perilaku fungsional | ISA/register/memory benar; timing tidak dijamin |
| Fast Virtualization | Dioptimalkan | **Tidak boleh** dianggap setara cycle-accurate; label jelas |
| Debug Mode | Inspeksi | State hardware & software dapat diinspeksi |

Setiap tampilan runtime wajib menampilkan badge mode aktif + label akurasi.

## Sidebar workspace: VM instances

- **Lebar:** 220 px.
- **Isi:** daftar instance VM + status:
  - `vm0 · running · rtl-accurate`
  - `vm1 · stopped · functional`
  - Item aktif: `accent_soft`.
  - Tombol `+ New VM`.
- **Bawah:** ringkasan resource (CPU, memory, storage terpakai).

## Navbar VM (16 tombol)

```
[35 Overview] [36 Manager] [37 HW Profile] [38 CPU] [39 Memory] [40 Bus]
[41 Peripherals] [42 Clock & Reset] [43 Device Tree] [44 Boot] [45 Storage]
[46 Network] [47 Runtime] [48 Debugger] [49 Snapshots] [50 Reports]
```

## Wireframe default VM (Runtime Monitor)

```
┌────┬────────────────────────────────────────────────────────────────────────┐
│    │ MIVON VM  Overview Manager Profile CPU Memory Bus Periph ...            │
│ ▣  ├──────────────────┬─────────────────────────────────────┬───────────────┤
│ V  │ VM INSTANCES     │ [Runtime] [uart.log]                │ INSPECTOR     │
│    │ [filter...]      │ ─────────────────────────────────── │ VM: vm0        │
│    │ ● vm0 running    │ Mode: RTL-Accurate  T=1,240 cycles  │ mode: rtl-accurate│
│    │   rtl-accurate   │ PC: 0x8000_0010   SP: 0x8000_FF00   │ state: running │
│    │ ○ vm1 stopped    │                                     │ pc: 0x80000010 │
│    │   functional     │ CPU  ┌──────────────────────────┐   │ cycles: 1240   │
│    │                  │      │ x0=0 x1=... PC=0x80000010│   │ interrupts: 2  │
│    │                  │      └──────────────────────────┘   │ uptime: 1.2us  │
│    │                  │ UART  tx: "OpenSBI v1.0\n"          │               │
│    │                  │ Bus   AXI read 0x80000000 → 0x13    │ [Pause][Reset]│
│    ├──────────────────┴─────────────────────────────────────┴───────────────┤
│    │ ▾ RUNTIME LOGS · TASKS                                                 │
│    │ [Logs 24] [Tasks 1]  boot: firmware loaded                              │
│    ├────────────────────────────────────────────────────────────────────────┤
│    │ Build vm ready · mode rtl-accurate · 1240 cyc · RSS 96MB · CPU 9%       │
└────┴────────────────────────────────────────────────────────────────────────┘
```

## Inspector VM

- Properti objek terpilih: VM (mode, state, PC, cycles), CPU register,
  memory region, bus transaction, peripheral, device-tree node, snapshot.
- Tombol kontekstual sesuai halaman (`Pause`, `Reset`, `Inspect memory`,
  `Restore snapshot`).

## Bottom panel VM

- **Runtime Logs:** log VM (firmware/OS/device), filter level.
- **Task Queue:** job boot, snapshot, restore, run.

## Status bar VM

`Build vm <state> · mode <mode> · <cycles> cyc · rev <r> · RSS · CPU%`

## Empty states

| Kondisi | Tampilan |
|---------|----------|
| Belum ada hardware model | `Belum ada hardware model — compile/elaborate dulu` |
| Belum ada VM | `Belum ada VM — buat instance di VM Manager` |
| VM stopped | Runtime: `VM berhenti — Start untuk menjalankan` |
| Belum ada snapshot | Snapshots: `Belum ada snapshot` |

## Status implementasi

- ✅ Implementasi P4 selesai (`workspaces/vm/overview.rs`, `derive/vm.rs`).
- Kartu ringkasan memakai data nyata: jumlah VM dari `Manager::list`, status runtime interpreter, hardware model dari MHIR, artefak sesi (`DesignSession`).
- Toolbar Start/Pause/Reset menjalankan `VmRuntime` (interpreter RV32/RV64); badge mode + label akurasi tampil di Overview, Runtime Monitor, dan Reports.
- Status bar workspace VM menampilkan `vm <name> · <state> · <mode efektif> (cfg <mode config>) · <cycles> cyc`.
- Kontrak akurasi: runtime interpreter selalu `FUNCTIONAL`/`DEBUG`; konfigurasi `rtl`/`cycle` ditandai di UI sebagai tidak diklaim cycle-accurate.
- Empty state jujur: belum ada hardware model, belum ada VM, VM stopped.
- P8 ✅ Snapshot `MIVSNAP1` v2 menyimpan state device MMIO (UART/CLINT/PLIC/block) bersama CPU + region memori; restore memvalidasi pasangan device (nama/base/size) dua arah dan menyinkronkan ulang garis IRQ.
