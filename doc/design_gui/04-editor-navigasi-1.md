# 04 — EDITOR 01–04: Explorer, Editor, Outline, Symbol Search

Semua halaman memakai shell yang sama (lihat `02-global-shell.md` dan
`03-editor-overview.md`). Yang berbeda hanya isi main canvas dan inspector.

---

## 01 — Explorer

**Fungsi:** file tree, struktur project, hierarchy RTL.

```
┌─ EXPLORER ──────────────────────────────┬─ INSPECTOR ────────────────────┐
│ [filter file...]        [Refresh]       │ File: rtl/chip.sv              │
│ ▾ opentitan/                            │ size: 2.4 KB · lines: 142      │
│   ▾ rtl/           12 file              │ module: chip_top               │
│     ▣ chip.sv      top · 142 L          │ deps: cpu_core, bus            │
│     ▣ cpu.sv       88 L                 │ last modified: ...             │
│     ▣ bus.sv       54 L                 │                                │
│   ▾ testbench/      5 file              │                                │
│     ○ tb_chip.sv                        │                                │
│   ▾ include/        8 file              │                                │
│ ▾ build/            artifacts           │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Tree menampilkan badge role file: `top`, `rtl`, `tb`, `pkg`, `inc`.
- Mode tampilan: **Tree** (default) dan **Flat list** (urut path).
- Filter teks; file non-SV tetap tampil redup.
- Klik file → tab Editor; klik kanan → menu konteks.
- Empty state: `Belum ada project — Open Project`.

---

## 02 — Editor

**Fungsi:** multi-tab code editor, syntax highlighting, code folding.

```
┌─ EDITOR ────────────────────────────────┬─ INSPECTOR ────────────────────┐
│ chip.sv ● │ cpu.sv │ bus.sv │ +          │ Cursor: Ln 12 Col 5            │
├─────────────────────────────────────────┤ token: identifier `ready`      │
│ 01 module chip_top (                    │ scope: module chip_top         │
│ 02   input  logic clk,                  │ decl: output logic ready       │
│ 03   input  logic rst_n,                │ type: logic (1 bit)            │
│ 04   output logic ready                 │ refs: 3                        │
│ 05 );                                   │                                │
│ 06   cpu_core u_cpu (.clk(clk), ...);   │ [Go to decl] [Find refs]       │
│ 07 endmodule                            │ [Rename]                       │
├─────────────────────────────────────────┤                                │
│ Ln 7 · Col 5 · Spaces: 2 · SystemVerilog│                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Mendukung tab ganda, split pane, folding, bracket matching, indent guide.
- Pencarian dalam file (`Ctrl+F`): bar overlay kanan atas, highlight
  monokrom, navigasi `n/N`.
- Go to line (`Ctrl+G`).
- Klik diagnostik di bottom panel → lompat ke baris.
- Inspector mengikuti posisi kursor (symbol di bawah cursor).

---

## 03 — Outline

**Fungsi:** navigasi module, interface, package, function, task.

```
┌─ OUTLINE ───────────────────────────────┬─ INSPECTOR ────────────────────┐
│ [filter...]              [current file] │ Symbol: chip_top               │
│ ▾ chip_top (module)      L1             │ kind: module                   │
│   • clk (input logic)    L2             │ ports: 3                       │
│   • rst_n (input logic)  L3             │ params: 0                      │
│   • ready (output logic) L4             │ children: u_cpu, u_bus         │
│   ▸ u_cpu : cpu_core     L6             │ file: chip.sv:1                │
│   ▸ u_bus : bus          L7             │                                │
│ ▸ package chip_pkg                      │ [Reveal in Editor]             │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Dua mode: **File aktif** (default) dan **Project** (semua module/package).
- Tree indentasi 16 px, ikon per kind: module `▣`, interface `◇`, package `◈`,
  function `ƒ`, task `▶`, signal `•`, parameter `π`.
- Klik item → scroll editor ke deklarasi.
- Menampilkan lokasi `L<n>` di kanan.
- Bila belum compile: outline dari AST parse; tanpa AST → kosong jujur.

---

## 04 — Symbol Search

**Fungsi:** pencarian symbol lintas seluruh project.

```
┌─ SYMBOL SEARCH ─────────────────────────┬─ INSPECTOR ────────────────────┐
│ [ 🔍 chip_                    ] [All ▾] │ Selected: chip_top             │
├─────────────────────────────────────────┤ module · rtl/chip.sv:1         │
│ 1  chip_top        module    rtl/chip.sv│ refs: 4                        │
│ 2  chip_pkg        package   rtl/chip.sv│ [Open] [Find references]       │
│ 3  chip_enable     signal    rtl/cpu.sv │                                │
│ 4  u_chip          instance  tb/tb.sv   │                                │
│ 5  chip_ctrl       interface rtl/if.sv  │                                │
│                                         │                                │
│ 5 hasil · ↑↓ navigasi · Enter buka      │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Kategori filter: Module, Interface, Package, Function, Task, Signal,
  Parameter, Macro, Instance, Text.
- Pencarian fuzzy case-insensitive; hasil menampilkan nama, kind, file:line.
- Keyboard: `↑/↓` pilih, `Enter` buka, `Tab` pindah kategori.
- Sumber: index simbol parser/elaborator (nyata), bukan hardcode.
- Empty state: `Tidak ada symbol cocok`.

## Status implementasi

- P1 ✅ 01 Explorer, 02 Editor (tab + nomor baris + highlight baris aktif), 03 Outline (ekstraksi deklarasi source), 04 Symbol Search (index compile nyata).
