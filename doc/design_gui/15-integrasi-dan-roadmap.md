# 15 — Integrasi Empat Workspace, Struktur Modul, dan Roadmap

## Satu sumber kebenaran

Satu project tidak boleh memiliki empat versi state desain yang tidak sinkron.
Gunakan **MIVON PROJECT SESSION**:

```
MIVON PROJECT SESSION
  Project ID · Design revision · Build configuration
        │
        ▼
SHARED DESIGN MODEL
  Symbols · Hierarchy · Source maps · Build artifacts
        │
  ┌─────┼──────────────┬──────────────────┐
  ▼     ▼              ▼                  ▼
EDITOR  SIMULATION     SYNTHESIS          VM
source  simulation     netlist            hardware runtime
revision artifacts    artifacts
```

Aturan integrasi:

1. **Editor** menghasilkan source revision.
2. **Simulation** mengonsumsi elaborated design.
3. **Synthesis** mengonsumsi elaborated design dan menghasilkan netlist.
4. **VM** mengonsumsi hardware model atau hasil lowering yang kompatibel —
   **bukan** langsung netlist synthesis tanpa adapter.
5. Setiap artifact memiliki **revision ID** dan **provenance**.
6. Perubahan RTL menandai artifact lama sebagai **STALE**, bukan menghapusnya
   diam-diam.

Tampilan stale: label `STALE` di header artifact/workspace + tombol
`Rebuild`. Artifact tetap bisa dibuka/dibaca dengan status stale.

## Kontrak hardware model (VM)

VM wajib memiliki kontrak hardware model yang jelas, meliputi:

- clock dan reset,
- memory map dan address space,
- bus dan interconnect,
- interrupt,
- device behavior.

Mode eksekusi wajib menampilkan kontrak akurasi:

| Mode | Label | Catatan |
|------|-------|---------|
| RTL-Accurate | `RTL-ACCURATE` | Cycle-accurate terhadap elaborated RTL |
| Functional | `FUNCTIONAL` | Perilaku fungsional; timing tidak dijamin |
| Fast Virtualization | `FAST` | Tidak boleh disamarkan setara cycle-accurate |
| Debug Mode | `DEBUG` | Inspeksi state hardware/software |

## Estimasi vs sign-off

- Synthesis Timing/Area/Power: angka estimasi berlabel `EST`; angka berbasis
  library + constraint berlabel `LIB`.
- Tanpa constraint, slack ditampilkan `—`.
- Laporan tidak pernah mengklaim sign-off fisik dari angka estimasi.

## Struktur modul software (target)

```
mivon-gui/
├── app/
│   ├── application.rs      # root app, window, event loop
│   ├── workspace.rs        # workspace aktif & routing
│   ├── navigation.rs       # definisi 4 workspace + 50 halaman
│   └── session.rs          # shared design session & artifact revision
├── shell/
│   ├── sidebar.rs          # global sidebar 4 workspace
│   ├── navbar.rs           # top navbar per workspace
│   ├── inspector.rs        # panel kanan properti objek
│   ├── bottom_panel.rs     # terminal/logs/diagnostics/tasks
│   └── statusbar.rs        # status bar
├── workspaces/
│   ├── editor/             # 8 file halaman: explorer, editor, outline,
│   │                       #   symbols, intelligence, diagnostics,
│   │                       #   dependency_graph, refactoring
│   ├── simulation/         # 12 file halaman: overview, run_control,
│   │                       #   testbench, waveform, signals, time_controller,
│   │                       #   events, processes, assertions, coverage,
│   │                       #   replay, reports
│   ├── synthesis/          # 14 file halaman: overview, source_analysis,
│   │                       #   elaboration, hierarchy, lowering, optimization,
│   │                       #   boolean, fsm, mapping, netlist, timing,
│   │                       #   area, power, reports
│   └── vm/                 # 16 file halaman: overview, manager,
│                           #   hardware_profile, cpu, memory, interconnect,
│                           #   peripherals, clock_reset, device_tree, boot,
│                           #   storage, network, runtime, debugger,
│                           #   snapshots, reports
├── integration/
│   ├── mivon_core.rs
│   ├── simulation_engine.rs
│   ├── synthesis_engine.rs
│   └── vm_engine.rs
└── resources/
    ├── icons/
    ├── themes/
    └── layouts/
```

Prinsip: **1 file = 1 tanggung jawab**. Tidak ada satu file GUI raksasa yang
berisi 50 halaman dan seluruh logika.

## Stack & persyaratan non-fungsional

- Rust, native rendering gpui.
- Virtualized panels untuk hierarchy dan signal dalam jumlah besar — wajib
  dasar, bukan opsional.
- Async job execution (worker thread + channel) untuk compile, simulasi,
  synthesis, formal, VM.
- Event-driven UI state; poll hanya notify bila ada event.
- GPU rendering opsional, bukan syarat agar GUI berjalan.
- Plugin interface untuk integrasi tool eksternal (desain lanjutan).

## Prioritas implementasi

| Tahap | Target | Hasil |
|-------|--------|-------|
| **P0** | GUI Shell | Global sidebar, top navbar, layout 5 zona, routing 4 workspace, tema hitam/putih |
| **P1** | Editor | 8 halaman aktif |
| **P2** | Simulation | 12 halaman aktif |
| **P3** | Synthesis | 14 halaman aktif |
| **P4** | VM | 16 halaman aktif |
| **P5** | Integration | Shared state, artifact revision, stale tracking |
| **P6** | Enterprise polish | Performance, persistence, diagnostics |
| **P7** | VM device runtime | Bus MMIO interpreter (UART/CLINT/PLIC/block), console/IRQ/storage nyata |
| **P8** | VM snapshot device + storage IRQ | State device MMIO masuk `MIVSNAP1` v2, statistik sektor block, IRQ UART→PLIC |

Prinsip implementasi: setiap tahap harus meninggalkan halaman yang berfungsi
dengan data nyata — bukan 50 halaman kosong.

## Checklist penilaian desain

- [x] Empat workspace dan 50 fitur navigasi sudah terpetakan ke 16 file.
- [x] Layout 5 zona konsisten di semua workspace.
- [x] Tema hitam default + tema putih; tanpa warna selain hitam/putih/abu-abu.
- [x] Setiap halaman punya wireframe, komponen, inspector, dan empty state.
- [x] Aturan data nyata, stale, estimasi vs sign-off, dan kontrak akurasi VM
      tertulis jelas.
- [x] Struktur modul software dan roadmap P0–P6 disetujui.

## Status implementasi

- P0 ✅ `app/session.rs` (`DesignSession`, `ArtifactKind`, revision + stale) terpasang di `MivonApp`; artifact dicatat saat compile/sim/synth selesai dan ditandai stale saat source berubah (compile ulang).
- P1 ✅ Editor 8 halaman aktif (modul `workspaces/editor/`).
- P2 ✅ Simulation 12 halaman aktif (modul `workspaces/simulation/`).
- P3 ✅ Synthesis 14 halaman aktif (modul `workspaces/synthesis/`, data pipeline nyata di `derive/synth.rs`).
- P4 ✅ VM 16 halaman aktif (modul `workspaces/vm/`, data nyata di `derive/vm.rs`: hardware model dari MHIR `mhir::extract`/`dump_mhir`, instance VM via `Manager` di `<project>/.mivon/machines`, runtime interpreter RV32/RV64 `Machine` dengan boot ELF/raw `.bin`, snapshot `MIVSNAP1` + metadata JSON, device tree + export `device-tree.dtb`, transaksi bus nyata dari `MemoryMap` recording, export `vm_report.txt`). Kontrak akurasi dijaga: runtime interpreter selalu `FUNCTIONAL` (atau `DEBUG`); bila config meminta `rtl`/`cycle`, UI menampilkan catatan bahwa mode tersebut tidak diklaim cycle-accurate. Data yang tidak tersedia ditampilkan `—` dengan catatan: frekuensi clock, protokol bus AXI/AHB/APB, model device/IRQ pending, statistik storage I/O, network backend, deteksi OS kernel.
- P5 ✅ Integration: `DesignSession` menyimpan `project_id`, `build_config`, `source_rev`, `source_fingerprint`; deteksi perubahan source berbasis fingerprint isi `.sv`/`.svh` (`fingerprint_paths`) menaikkan `source_rev` dan menandai artifact lama stale tanpa menghapusnya. Stale dilacak per workspace (`stale_artifacts_for`: Simulation mengikutkan Elaborated, Synthesis mengikutkan Elaborated+Netlist, VM mengikutkan Elaborated+VM). UI menampilkan badge `STALE <artifact>` + tombol `Rebuild` di navbar dan banner stale di atas main canvas (semua halaman); `Rebuild` memilih aksi sesuai kondisi: compile bila elaborated stale, run ulang bila hanya simulation stale, synth bila elaborated segar dan synthesis stale. Status bar menampilkan `rN!` untuk artifact stale; Task Queue menampilkan status stale semua artifact (elaborated, simulation, synthesis, vm).
- P6 ✅ Enterprise polish: **performance** — ring buffer `debug_events` dibatasi `MAX_LOG_EVENTS=2000`, `term_lines` dibatasi `MAX_TERM_LINES=2000`, list halaman besar sudah dibatasi + footer "+N lainnya", poll timer 100ms hanya `cx.notify()` saat ada event, data VM di-refresh lazy. **persistence** — `WorkspaceState` menyimpan project, `max_time`, tema, workspace/halaman aktif, status & tab bottom panel, sidebar, dan VM terpilih; penulisan atomik via `workspace.json.tmp` + rename; field baru `#[serde(default)]` kompatibel dengan file lama; disimpan saat buka project, navigasi/pindah workspace, toggle panel/tema, dan perubahan tema. **diagnostics** — log event GUI ditulis persisten ke `<config>/mivon/session.log` dengan rotasi 2 MiB (`session.log.1`), `gui.log`/`crash.log` tetap untuk fase startup dan panic; aksi `Export Diagnostics` (palette + tombol Export di tab Diagnostics bottom panel) menulis `<project>/.mivon/diagnostics.txt` berisi project, workspace/halaman, tema, revision + stale artifact, diagnostik, log terakhir, status runtime/VM, info sistem, dan path file log.
- P8 ✅ Snapshot device MMIO + statistik storage + IRQ UART: `mivon-vm` menaikkan format snapshot ke `MIVSNAP1` v2 dengan `DeviceSnapshot` (nama/base/size + blob state) untuk device yang mendukung `MmioDevice::snapshot_state`/`restore_state` — UART 16550, CLINT, PLIC, block device; `Machine::restore` memvalidasi pasangan device dua arah dan menyinkronkan ulang garis IRQ. `MemoryMap::sync_plic_sources` menyinkronkan level IRQ device ke bit pending PLIC (UART→src 10, block→src 1, PLIC→external 11); `Serial16550::irq_pending` mensyaratkan RX + IER ERBFI dan IIR melaporkan `0x04` saat pending; `BlockDevice` melacak `sectors_read`/`sectors_written`, command Write menulis sector ke image (image dibuka read+write), dan bug bit-index enable/pending register PLIC diperbaiki. GUI `derive/vm_devices.rs` membungkus state device + statistik akses ke snapshot, region PLIC diperluas ke 4 MiB, halaman Snapshots menampilkan device tersnapshot, dan `vm_report.txt` tetap memuat `[runtime_devices]`. Catatan jujur: nilai `used` storage kini dilacak sebagai blok teralokasi (sparse image); decode MMIO claim/threshold PLIC masih memakai peta internal yang sama dengan enable.
- P7 ✅ Runtime device MMIO untuk VM: `mivon-vm` menambah `mmio` (`MmioDevice`/`MmioRegion`) dan dispatch MMIO di `MemoryMap` (pencatatan transaksi tetap jalan), `Machine` men-tick device tiap instruksi dan meneruskan rising-edge IRQ ke CPU, `Plic::any_pending`, getter `BlockDevice`; bug tulis `MTIMECMP`/`MTIME` CLINT (mask/shift nilai lama) diperbaiki. GUI `derive/vm_devices.rs` memasang device standar RISC-V — UART 16550 `0x1000_0000`, CLINT `0x0200_0000`, PLIC `0x0C00_0000`, block `0x1001_0000` (image dari `[storage].image`/`block`) — untuk arsitektur RISC-V; `VmRuntime` mengumpulkan output UART ke console, melacak `interrupts` (rising-edge), `runtime_devices`, dan menampilkannya live di halaman Peripherals, Hardware Debugger (tab Interrupts + bus trace termasuk MMIO), Storage, dan `vm_report.txt` (`[runtime_devices]`). Catatan jujur: state device MMIO belum masuk snapshot `MIVSNAP1`; statistik sektor/used storage kini dilacak, IRQ UART belum dilacak.

- P1 ✅ Formal verification (BMC) kini dapat dipicu dari GUI (Ctrl+Shift+V / Command Palette "Formal Verification") pada design ter-elaborasi; hasil per assertion ditampilkan di log, disimpan di `formal_report`, dan ditampilkan di halaman Simulation Reports (kartu Formal Verification + tombol Formal).
- P1 ✅ VM Overview field Bus kini diisi dari memory map RTL (memory / memory + MMIO) alih-alih "—".
