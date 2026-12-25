# 03 — Workspace EDITOR: Shell & Tata Letak

Workspace EDITOR adalah tempat menulis dan memeriksa source SystemVerilog,
Verilog, dan SVH. Editor **tidak** menjalankan simulasi atau synthesis.

## Peran dalam platform

- Menghasilkan **source revision** untuk shared design model.
- Menyediakan navigasi file, tab, syntax highlighting, dan code intelligence
  khas editor modern, tetapi berfokus pada ekosistem Mivon.

## Sidebar workspace: Project files

- **Lebar:** 220 px (bisa collapse ke 0).
- **Header:** nama project + tombol refresh.
- **Isi:** file tree project:
  - Folder `▾/▸`, file `.sv`, `.svh`, `.v`, `.f`, `.mivon`, `.mv`.
  - File aktif: `accent_soft`, teks `text`.
  - Klik → buka di tab editor. Klik kanan → menu (Open, Reveal in Finder,
    Copy Path, Add to Filelist).
  - Dibatasi 100 baris terlihat + virtualisasi; footer `… N file lainnya`.
- **Bawah sidebar:** filter cepat file (`Ctrl+P`-like) dan daftar Recent Files.

## Navbar EDITOR (8 tombol)

```
[01 Explorer] [02 Editor] [03 Outline] [04 Symbol Search]
[05 Code Intelligence] [06 Lint & Diagnostics] [07 Dependency Graph] [08 Refactoring]
```

## Wireframe default Editor

```
┌────┬────────────────────────────────────────────────────────────────────────┐
│    │ MIVON  EDITOR  Explorer Editor Outline Symbols Intel Lint Graph Refactor│
│ ▣  ├──────────────────────┬───────────────────────────────┬────────────────┤
│ E  │ PROJECT              │ chip.sv ×  cpu.sv ×  bus.sv × │ INSPECTOR      │
│    │ ▾ opentitan          │ ───────────────────────────── │ Symbol: chip_top│
│    │   ▾ rtl              │ 01 module chip_top (          │ kind: module   │
│    │     chip.sv          │ 02   input logic clk,         │ file: chip.sv  │
│    │     cpu.sv           │ 03   input logic rst_n,       │ ports: 3       │
│    │     bus.sv           │ 04   output logic ready       │ params: 0      │
│    │   ▸ include          │ 05 );                         │                │
│    │   ▸ testbench        │ 06   cpu_core u_cpu (...);    │                │
│    │                      │ 07 endmodule                  │                │
│    ├──────────────────────┴───────────────────────────────┴────────────────┤
│    │ ▾ PROBLEMS · TERMINAL · OUTPUT · TASKS                                 │
│    │ [Diagnostics 2] [Terminal] [Output] [Tasks]                            │
│    │ chip.sv:12:5  WARN  signal 'unused_dbg' tidak pernah dibaca             │
│    ├────────────────────────────────────────────────────────────────────────┤
│    │ SystemVerilog · UTF-8 · Ln 7 Col 5 · Build idle · LSP ●                │
└────┴────────────────────────────────────────────────────────────────────────┘
```

## Layout tab editor

- Tab bar: satu tab per file terbuka, dengan indikator dirty (`●`), ikon
  language, tombol close. Tab aktif: `card`, garis atas `accent`.
- Tab dapat dipecah 2 pane vertikal (split editor).
- Gutter kiri: nomor baris (lebar 44 px, `text_dim`), penanda diagnostik
  (`!` warning, `✕` error, `●` info), breakpoint/fold marker.

## Area code editor

- Monospace, latar `bg`, teks `text`.
- Syntax highlighting monokrom: keyword bold `#FFFFFF`, string `#D9D9D9`,
  komentar miring `#737373`, angka `#FFFFFF`, preprocessor `#B3B3B3`.
- Baris aktif: latar `#0F0F0F` + garis kiri 2 px `accent`.
- Selection: latar `#2A2A2A`.
- Folding gutter `▾/▸`.
- Inline diagnostic: squiggle bergaris bawah; hover menampilkan pesan.
- Minimap opsional (lebar 60 px, off-by-default).

## Inspector Editor

- Menampilkan symbol di posisi kursor: nama, kind (module/interface/package/
  function/task/signal/param), file, baris, port, parameter, dokumentasi
  komentar di atas deklarasi.
- Tombol: `Go to declaration`, `Find references`, `Rename`, `Show in Outline`.

## Bottom panel Editor

- **Diagnostics:** daftar error/warning file aktif + seluruh project, klik
  melompat ke lokasi.
- **Terminal:** terminal terintegrasi (TODO implementasi; desain tetap
  disediakan).
- **Output:** hasil format, generate `.sv` dari `.mv`, lint.
- **Tasks:** job async (parse, lint, format).

## Status & empty state

| Kondisi | Tampilan |
|---------|----------|
| Belum ada project | Canvas: `Buka project untuk mulai (Ctrl+O)` |
| Belum ada file terbuka | Tab kosong + hint `Ctrl+P untuk membuka file` |
| LSP belum aktif | Status bar `LSP ○`, inspector menampilkan data statis parser |
| File gagal dibaca | Banner `ERR` di atas canvas dengan path + pesan |

## Status implementasi

- P1 ✅ Workspace EDITOR aktif: sidebar file tree (Explorer), tab multi-file (`WorkspaceShell.open_tabs`), shell 5 zona.
- P1 ✅ Format file aktif kini terimplementasi: `Ctrl+Shift+F` atau Command Palette "Format Active File" menjalankan `mfmt` (`mivon_tools::fmt::format_source`), menulis balik ke disk, dan memuat ulang file ke editor (Output panel).
- P1 ✅ Syntax highlighting kini terpasang di editor: `crate::syntax::highlight_line` dirender per baris (monokrom: keyword putih, komentar abu-abu dim, angka abu-abu terang).
- P1 ✅ Clock frequency pada VM Hardware Profile kini diisi dari `state.clock_reset_info` (MHz/ns) bila analisis clock tersedia.
- P1 ✅ Power Analysis kini menampilkan aktivitas nyata dari waveform (jumlah sinyal, total transisi, t_max) alih-alih hanya `—`.
- P1 ✅ VM Storage `used` kini dilacak dari blok teralokasi disk (mendukung sparse image) alih-alih `—`.
- P1 ✅ Editor inspector kini menampilkan jumlah referensi token dari `compile_info.ref_counts`.
- P1 ✅ VM Hardware Profile field Bus kini diisi dari memory map RTL (memory / memory + MMIO) alih-alih `—`.
- P1 ✅ Terminal/debug mendukung perintah `goto <n>` untuk memindahkan cursor editor ke baris n.
- P1 ✅ Terminal kini mencatat riwayat perintah (`history`) dan melacak status `term_running` (selesai saat `TermExit`).
- P1 ✅ Editor menampilkan kandidat autocomplete (sinyal/parameter yang cocok dengan token di bawah cursor).
- P1 ✅ Save file aktif (Ctrl+S / Command Palette) menulis `source_text` ke disk.
- P1 ✅ Tema dapat diganti dengan Ctrl+T (Dark → Light → HighContrast).
- P1 ✅ Waveform viewer mendukung tombol Export CSV (menulis waveform.csv).
- P1 ✅ Editor tab kini memiliki tombol tutup (×) untuk menutup tab.
- P1 ✅ Editor mendukung filter baris via terminal: `filter <teks>` / `filter clear`.
- P1 ✅ Waveform viewer mendukung tombol Pan kiri/kanan untuk menggeser jendela cursor A/B.
- P1 ✅ Generate `.sv`/`.svh` dari `.mv`/`.mvh` aktif kini terimplementasi: `Ctrl+Shift+G` atau Command Palette "Generate .sv from .mv" menjalankan `mgen` (`mivon_tools::gen::run`), menulis output ke disk, lalu membuka file hasil.
- P1 ✅ Terminal backend kini terhubung ke UI: `spawn_term` mengalirkan stdout/stderr ke `state.term_lines`, ditampilkan di tab Terminal bottom panel; `trigger_terminal` menangani `debug`/`dbg`/`clear` dan perintah shell.
- P1 ✅ Debugger command parser (`trigger_debug_cmd`) kini terimplementasi: `break cycle/change/eq`, `watch`, `unbreak`, `unwatch`, `print`, `breakpoints`, `watchpoints`.
- P1 ✅ Editor kini menampilkan minimap sederhana (strip vertikal yang menandai baris aktif).
