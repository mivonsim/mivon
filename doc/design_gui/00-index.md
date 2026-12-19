# 00 — Indeks & Ringkasan Desain Tata Letak Mivon GUI 2.0

Dokumen ini adalah peta dari 16 file desain di `doc/design_gui/`. Semua dokumen
berisi **rancangan tata letak UI**, belum implementasi. Warna yang dipakai hanya
hitam, putih, dan abu-abu; **mode malam (hitam) adalah default**.

## Tujuan

- Mivon GUI menjadi **Industrial Hardware Engineering Platform**: satu aplikasi
  untuk menulis RTL, mensimulasikan, mensintesis, dan menjalankan VM dari desain
  yang sama.
- Struktur navigasi: **4 workspace** dengan **50 tujuan navigasi** khusus.
- Tidak ada satu file GUI raksasa. Setiap workspace dan halaman dipisah menjadi
  modul sendiri.

## Empat workspace

| # | Workspace | Fitur | Fokus | Canvas utama | Inspector |
|---|-----------|-------|-------|--------------|-----------|
| 1 | **EDITOR** | 8 | Menulis & memeriksa source RTL | Code editor | Symbol info |
| 2 | **SIMULATION** | 12 | Menjalankan & menganalisis perilaku | Waveform | Signal properties |
| 3 | **SYNTHESIS** | 14 | RTL → representasi hardware | Netlist | Cell properties |
| 4 | **VM** | 16 | Menjalankan VM dari model hardware | VM runtime | Hardware state |

Total: **8 + 12 + 14 + 16 = 50 fitur navigasi**.

## Peta dokumen (16 file)

| File | Isi |
|------|-----|
| `00-index.md` | Indeks, ringkasan, peta 50 fitur |
| `01-prinsip-dan-tema.md` | Prinsip desain, tema hitam/putih, token warna, tipografi, spacing |
| `02-global-shell.md` | Global sidebar, top navbar, main canvas, inspector, bottom panel, status bar |
| `03-editor-overview.md` | Workspace EDITOR: shell, sidebar project files, wireframe |
| `04-editor-navigasi-1.md` | Editor 01–04: Explorer, Editor, Outline, Symbol Search |
| `05-editor-navigasi-2.md` | Editor 05–08: Code Intelligence, Lint & Diagnostics, Dependency Graph, Refactoring |
| `06-simulation-overview.md` | Workspace SIMULATION: shell, sidebar signal hierarchy, wireframe waveform |
| `07-simulation-navigasi-1.md` | Simulation 09–14: Overview, Run Control, Testbench, Waveform, Signal Browser, Time Controller |
| `08-simulation-navigasi-2.md` | Simulation 15–20: Event Inspector, Process Monitor, Assertion Monitor, Coverage, Replay Studio, Reports |
| `09-synthesis-overview.md` | Workspace SYNTHESIS: shell, pipeline, sidebar design hierarchy, wireframe netlist |
| `10-synthesis-navigasi-1.md` | Synthesis 21–27: Overview, Source Analysis, Elaboration, Hierarchy, Lowering, Optimization, Boolean |
| `11-synthesis-navigasi-2.md` | Synthesis 28–34: FSM, Technology Mapping, Netlist Viewer, Timing, Area, Power, Reports |
| `12-vm-overview.md` | Workspace VM: shell, arsitektur VM, sidebar instance, wireframe runtime |
| `13-vm-navigasi-1.md` | VM 35–42: Overview, Manager, Hardware Profile, CPU, Memory, Bus, Peripherals, Clock & Reset |
| `14-vm-navigasi-2.md` | VM 43–50: Device Tree, Boot, Storage, Network, Runtime, Debugger, Snapshots, Reports |
| `15-integrasi-dan-roadmap.md` | Shared design session, artifact revision/stale, kontrak akurasi, struktur modul, roadmap P0–P6 |

## Peta 50 fitur navigasi

### EDITOR (8)
01 Explorer · 02 Editor · 03 Outline · 04 Symbol Search · 05 Code Intelligence ·
06 Lint & Diagnostics · 07 Dependency Graph · 08 Refactoring

### SIMULATION (12)
09 Simulation Overview · 10 Run Control · 11 Testbench · 12 Waveform ·
13 Signal Browser · 14 Time Controller · 15 Event Inspector · 16 Process Monitor ·
17 Assertion Monitor · 18 Coverage · 19 Replay Studio · 20 Simulation Reports

### SYNTHESIS (14)
21 Synthesis Overview · 22 Source Analysis · 23 Elaboration · 24 Design Hierarchy ·
25 Process Lowering · 26 Logic Optimization · 27 Boolean Analysis · 28 FSM Extraction ·
29 Technology Mapping · 30 Netlist Viewer · 31 Timing Analysis · 32 Area Analysis ·
33 Power Analysis · 34 Synthesis Reports

### VM (16)
35 VM Overview · 36 VM Manager · 37 Hardware Profile · 38 CPU Configuration ·
39 Memory Manager · 40 Bus & Interconnect · 41 Peripheral Manager · 42 Clock & Reset ·
43 Device Tree · 44 Boot Manager · 45 Storage Manager · 46 Network Manager ·
47 Runtime Monitor · 48 Hardware Debugger · 49 VM Snapshots · 50 VM Reports

## Keputusan desain kunci

1. **Global sidebar hanya berisi 4 workspace.** Navigasi fitur berada di top
   navbar yang berubah sesuai workspace aktif.
2. **Tema monokrom**: hitam, putih, abu-abu. Mode malam (hitam) default; mode
   terang (putih) tersedia sebagai pilihan.
3. **Data nyata, bukan dummy.** Nilai kosong ditampilkan jujur (`—` atau
   "belum ada data").
4. **Satu sumber kebenaran**: `MIVON PROJECT SESSION` + shared design model.
   Artifact memiliki revision ID; perubahan RTL menandai artifact lama stale.
5. **Virtualisasi list wajib** untuk hierarchy dan signal dalam jumlah besar.
6. **Estimasi dibedakan dari hasil sign-off** (timing/area/power synthesis,
   mode eksekusi VM).


## Status implementasi (diupdate tiap tahap)

| Tahap | Target | Status |
|-------|--------|--------|
| P0 | GUI Shell (sidebar 4 workspace, navbar per workspace, 5 zona, routing 50 halaman, tema hitam default/putih) | ✅ selesai |
| P1 | Editor (8 halaman aktif) | ✅ selesai |
| P2 | Simulation (12 halaman aktif) | ✅ selesai |
| P3 | Synthesis (14 halaman aktif) | ✅ selesai |
| P4 | VM (16 halaman aktif) | ✅ selesai |
| P5 | Integration (shared state, artifact revision, stale tracking) | ✅ selesai |
| P6 | Enterprise polish (performance, persistence, diagnostics) | ✅ selesai |
| P7 | Runtime device MMIO VM (UART 16550, CLINT, PLIC, block) + console/IRQ/storage nyata | ✅ selesai |
| P8 | Snapshot device MMIO (`MIVSNAP1` v2) + statistik sektor storage + IRQ UART→PLIC | ✅ selesai |

Catatan P0: modul baru `app/` (`navigation.rs` 4 workspace/50 halaman,
`session.rs` shared design session + stale, `workspace.rs` shell state,
`application.rs` root), `shell/` (sidebar, navbar, inspector, bottom_panel,
statusbar, palette), `workspaces/` dispatcher 4 workspace. Tema monokrom
dinamis (Dark default, Light, HighContrast). File panel ratatui lama dan
file yatim dihapus.

Catatan P3: pipeline synthesis nyata di `derive/synth.rs` (SYN check → SIR
lowering → pass optimizer → netlist generik → tech mapping fpga-x7 → STA +
estimasi area → FSM extraction). `SynthData` disimpan di `GuiState` lewat
`GuiEvent::SynthDone`; tombol Run synthesis (F6, `GuiEvent::SynthRequested`)
menjalankan worker `spawn_synth`. 14 halaman `workspaces/synthesis/` aktif
dengan label `EST` jujur; halaman Power menampilkan `—` (belum ada model
daya). Status bar menampilkan `synth cells <N> · area <v> u (EST)` saat
workspace SYNTHESIS aktif.
