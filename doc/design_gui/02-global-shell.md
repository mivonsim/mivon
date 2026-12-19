# 02 — Global Shell: Layout & Zona

Global shell dipakai oleh keempat workspace. Yang berubah antar-workspace hanya:
isi sidebar (panel konteks), tombol top navbar, dan isi main canvas.

## Wireframe global (1200×800)

```
┌────┬────────────────────────────────────────────────────────────────────────┐
│    │  MIVON   [ EDITOR ]  Explorer Editor Outline Symbols Intel Lint Graph  │ 44
│ ▣  │          Refactor                                  ● design · idle    │
│ 01 ├──────────────────────────┬──────────────────────────────────┬──────────┤
│    │                          │                                  │          │
│ ▣  │  WORKSPACE SIDEBAR       │  MAIN CANVAS                     │ INSPECTOR│
│ 02 │  (konteks workspace)     │                                  │          │
│    │  ┌────────────────────┐  │  ┌────────────────────────────┐  │ Properties│
│ ▣  │  │ Project files      │  │  │ tab1  tab2  tab3           │  │ detail   │
│ 03 │  │ ▾ rtl              │  │  ├────────────────────────────┤  │ objek    │
│    │  │   chip.sv          │  │  │                            │  │ terpilih │
│ ▣  │  │   cpu.sv           │  │  │  isi utama workspace       │  │          │
│ 04 │  │ ▸ testbench        │  │  │                            │  │          │
│    │  │                    │  │  │                            │  │          │
│    ├──────────────────────┴──┴──────────────────────────────────┴──────────┤
│    │  ▾ BOTTOM PANEL   Terminal · Diagnostics · Logs · Task Queue           │ 180
│    │  [Terminal] [Diagnostics 2] [Logs] [Tasks 0]                           │
│    │  log baris 1 ...                                                       │
│    ├────────────────────────────────────────────────────────────────────────┤
│    │ SystemVerilog · UTF-8 · Ln 7 Col 5 · Build idle · Target default       │ 26
└────┴────────────────────────────────────────────────────────────────────────┘
  56 / 220
```

## 1. Global sidebar

- **Fungsi:** memilih empat workspace.
- **Lebar:** 56 px (rail ikon) atau 220 px (expanded, menampilkan nama).
- **Isi:** logo di atas, lalu 4 item berurutan:
  1. `EDITOR` — ikon pensil/kode, badge `08`
  2. `SIMULATION` — ikon gelombang, badge `12`
  3. `SYNTHESIS` — ikon chip/netlist, badge `14`
  4. `VM` — ikon monitor/CPU, badge `16`
- **Status aktif:** latar `accent_soft`, garis kiri 2 px `accent`, teks `text`.
- **Non-aktif:** teks `text_dim`, hover `hover`.
- **Bawah rail:** tombol toggle expand/collapse sidebar dan tombol tema
  (bulan/matahari: hitam ↔ putih).

## 2. Top navbar

- **Tinggi:** 44 px, latar `surface`, border bawah `border`.
- **Kiri:** logo `⬡ MIVON` + pemisah + nama workspace aktif (`EDITOR`).
- **Tengah:** tombol navigasi fitur workspace aktif (8/12/14/16 tombol).
  Tombol aktif: `accent_soft` + teks `text`; non-aktif: `text_muted`, hover
  `hover`. Bila tidak muat: scroll horizontal, tombol aksi kanan tidak boleh
  menyusut.
- **Kanan:** badge status design (dot + `design ready` / `no design`), badge
  artifact (`rev`), dan tombol global (Open, Command Palette, Settings).

## 3. Main canvas

- Area kerja utama, `flex_1`, latar `bg`, padding 12 px.
- Setiap halaman memiliki header tipis (judul + ringkasan metrik) dan body.
- Tab bar di dalam canvas untuk dokumen terbuka (file editor, waveform,
  netlist, laporan) dengan tinggi 32 px.
- Canvas dapat dipecah (split vertikal/horizontal) maksimal 2 pane pada
  Editor dan Simulation.

## 4. Inspector (panel kanan)

- **Lebar:** 300–340 px, collapsible (default terbuka di workspace selain
  Editor).
- **Fungsi:** properti dan detail objek yang dipilih di main canvas.
- **Struktur:**
  1. Header: jenis objek + nama + tombol pin/close.
  2. Body: daftar `key — value` (label `text_dim`, nilai `text`, monospace
     untuk angka/identifier).
  3. Footer: aksi kontekstual (Go to source, Add to waveform, Run to here).
- Bila tidak ada seleksi: tampilkan `— Pilih objek di canvas`.

## 5. Bottom panel

- **Tinggi:** default 180 px, collapsible menjadi strip 28 px.
- **Tab:** `Terminal`, `Diagnostics`, `Logs`, `Task Queue`.
- **Isi per workspace:**
  - Editor → Terminal + Diagnostics + Problems.
  - Simulation → Simulation Logs + Task Queue.
  - Synthesis → Synthesis Logs + Task Queue.
  - VM → Runtime Logs + Task Queue.
- **Task Queue:** daftar job async (compile, sim, synth, formal, VM boot)
  dengan status `queued / running / done / failed / cancelled`, progress bar
  monokrom, tombol cancel.
- Strip tertutup menampilkan label tab aktif + jumlah diagnostik.

## 6. Status bar

- **Tinggi:** 26 px, latar `surface`, border atas `border`.
- **Kiri:** bahasa/mode (`SystemVerilog`), encoding (`UTF-8`), posisi kursor
  (`Ln 7 · Col 5`).
- **Tengah:** build state (`idle / compiling / simulating / synthesizing`),
  target, artifact revision.
- **Kanan:** memori (`RSS`), CPU %, jumlah task berjalan, indikator LSP.

## Pola interaksi antar-zona

| Aksi | Efek |
|------|------|
| Klik item di sidebar | Memuat konten ke canvas utama (navigasi konteks) |
| Klik objek di canvas | Mengisi Inspector dengan properti objek |
| Klik dua kali objek | Buka sumber / tab terkait |
| Klik diagnostik | Lompat ke file:baris di Editor |
| Tekan `Ctrl+Shift+P` | Command palette overlay di tengah layar |
| Tekan `Ctrl+J` | Toggle bottom panel |
| Tekan `Ctrl+B` | Toggle inspector |
| F7 / F5 / F8 / F9 / F10 | Compile / Run / Pause / Stop / Restart (global) |

## Aturan responsif

- Lebar < 1000 px: inspector otomatis tertutup; sidebar menjadi rail ikon.
- Tinggi < 640 px: bottom panel tertutup menjadi strip.
- Area kanvas tidak pernah < 320 px lebar; tombol aksi kanan navbar
  `flex_shrink_0`.

## Status implementasi

- P0 ✅ Shell 5 zona aktif: `shell/sidebar.rs` (4 workspace), `shell/navbar.rs` (nav per workspace + aksi global), `shell/inspector.rs`, `shell/bottom_panel.rs` (Terminal/Diagnostics/Logs/Task Queue), `shell/statusbar.rs` (build state, rev, RSS, tasks, LSP), `shell/palette.rs`.
- P0 ✅ Routing 50 halaman via `app/navigation.rs` + `workspaces/mod.rs` (halaman workspace diisi pada tahap P1–P4).
- P5 ✅ Navbar menampilkan badge stale per workspace + tombol `Rebuild`; banner stale di atas main canvas (semua halaman) memakai `DesignSession::stale_artifacts_for` dan aksi `MivonApp::rebuild_workspace`.
- P6 ✅ Persistence layout UI (workspace/halaman, bottom panel, sidebar, VM terpilih) + tema lewat `workspace.json` atomik; tab Diagnostics punya tombol `Export` (laporan ke `.mivon/diagnostics.txt`); log event persisten di `session.log` (rotasi 2 MiB).
