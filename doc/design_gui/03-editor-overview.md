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
