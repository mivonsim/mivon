# 05 — EDITOR 05–08: Code Intelligence, Lint, Dependency, Refactoring

---

## 05 — Code Intelligence

**Fungsi:** autocomplete, type resolution, declaration lookup.

```
┌─ CODE INTELLIGENCE ─────────────────────┬─ INSPECTOR ────────────────────┐
│ Context: module chip_top · cursor L6 C18│ Symbol: cpu_core               │
├─────────────────────────────────────────┤ kind: module                   │
│ Autocomplete  (popup di editor)         │ ports: clk, rst_n, bus_i, bus_o│
│ ▸ u_cpu : cpu_core      (instance)      │ type inference:                │
│   u_bus : bus           (instance)      │   clk   → logic (1)            │
│   chip_pkg::WIDTH       (param = 32)    │   ready → logic (1)            │
│   $clog2                (system fn)     │                                │
│                                         │                                │
│ Type resolution (panel)                 │                                │
│ name      type        resolved from     │                                │
│ clk       logic [0:0] module port       │                                │
│ u_cpu     cpu_core    rtl/cpu.sv        │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

Fitur yang ditampilkan:

1. **Module-aware autocomplete** — daftar module/instance/port/param sesuai
   scope.
2. **Port connection suggestions** — saat menulis `u_x (`, tampilkan daftar
   port module target + tombol isi otomatis `.port(signal)`.
3. **Signal type inference** — panel/tooltip tipe hasil resolusi.
4. **Parameter resolution** — nilai parameter ter-resolve + asal definisi.
5. **Cross-file declaration navigation** — `F12` / Ctrl+klik.
6. **Interface compatibility checking** — daftar mismatch port (label `ERR`).

Layout: halaman ini menampilkan ringkasan "workspace intelligence" (tabel
symbol + tipe + asal), sedangkan popup autocomplete muncul di Editor.

---

## 06 — Lint & Diagnostics

**Fungsi:** deteksi kesalahan RTL/SV/SVH dan warning.

```
┌─ LINT & DIAGNOSTICS ────────────────────┬─ INSPECTOR ────────────────────┐
│ Summary: 0 error · 2 warning · 1 info   │ Selected: W-012                │
│ [ ] errors [x] warnings [x] info        │ rule: unused-signal            │
├─────────────────────────────────────────┤ file: rtl/cpu.sv:42:5          │
│ SEV  LOCATION          RULE       MSG   │ signal: dbg_unused             │
│ WARN cpu.sv:42:5       unused     ...   │ fix: hapus deklarasi           │
│ WARN bus.sv:18:3       width      ...   │ [Go to source] [Apply fix]     │
│ INFO chip.sv:7:1       latch      ...   │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

Kategori pemeriksaan (semua data nyata dari linter/elaborator):

| Pemeriksaan | Deteksi |
|-------------|---------|
| Unused signal | Sinyal tidak pernah dibaca |
| Multiple driver | Sinyal ditulis >1 driver |
| Combinational loop | Loop kombinasional |
| Incomplete sensitivity | `always_comb`/sensitivity tidak lengkap |
| Width mismatch | Lebar assignment/operasi tidak cocok |
| Clock domain warning | Sinyal lintas domain clock |

- Klik baris → lompat ke Editor di baris/kolom.
- Filter severity + pencarian teks.
- Baris terpilih mengisi inspector (rule, file, lokasi, saran fix).
- Empty state: `Tidak ada diagnostik — jalankan lint atau compile`.

---

## 07 — Dependency Graph

**Fungsi:** visualisasi hubungan module, package, interface.

```
┌─ DEPENDENCY GRAPH ──────────────────────┬─ INSPECTOR ────────────────────┐
│ [search module...]  Layout: [Tree ▾]    │ Module: chip_top               │
├─────────────────────────────────────────┤ depends on:                    │
│                                         │   cpu_core  (x1)  rtl/cpu.sv   │
│         ┌──────────┐                    │   bus       (x1)  rtl/bus.sv   │
│         │ chip_top │◀── root           │ used by:                       │
│         └────┬─────┘                    │   tb_chip   (x1)  tb/tb_chip.sv│
│        ┌─────┴─────┐                    │ package refs: chip_pkg         │
│   ┌────▼───┐  ┌────▼───┐                │ [Show in Outline]              │
│   │ cpu_core│  │ bus    │               │                                │
│   └────────┘  └────────┘                │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Mode layout: **Tree** (root di atas, anak ke bawah), **Graph** (force
  sederhana), dan **List** (tabel: parent → child × count).
- Node: module `▣`, interface `◇`, package `◈`.
- Edge berlabel jumlah instance.
- Klik node → inspector menampilkan dependensi keluar/masuk + file sumber.
- Cycle dependency ditandai garis putus-putus + label `CYCLE`.
- Klik dua kali node → buka file.
- Data dari graph module hasil parse/elaborasi (nyata).

---

## 08 — Refactoring

**Fungsi:** rename symbol, extract module, import management.

```
┌─ REFACTORING ───────────────────────────┬─ INSPECTOR ────────────────────┐
│ Target: [chip_top        ▾] (module)    │ Rencana refactor               │
├─────────────────────────────────────────┤ action: rename-symbol          │
│ ▸ Rename Symbol                         │ target: chip_top → chip_core   │
│   [chip_core              ] [Preview]   │ occurrences: 7 file, 12 lokasi │
│   Preview perubahan:                    │ conflict: 0                    │
│   rtl/chip.sv:1   module chip_top → ... │                                │
│   rtl/chip.sv:6   chip_top u_... → ...  │ [Apply] [Cancel]               │
│                                         │                                │
│ ▸ Extract Module                        │                                │
│   pilih range di Editor → [Extract]     │                                │
│ ▸ Import Management                     │                                │
│   package chip_pkg: import list/status  │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

Kemampuan:

1. **Rename symbol** — lintas file, preview diff sebelum apply.
2. **Extract module** — dari selection di Editor menjadi module baru.
3. **Import management** — daftar `import pkg::*` / `import pkg::item`,
   deteksi unused/duplikat.

- Semua perubahan menampilkan **preview** dan konfirmasi.
- Setelah apply, source revision naik → artifact lama ditandai `STALE`.
- Bila target tidak ditemukan / belum ada project: empty state jujur.
- Tidak ada perubahan otomatis tanpa persetujuan pengguna.

## Status implementasi

- P1 ✅ 05 Code Intelligence (kandidat autocomplete, type resolution, port top module), 06 Lint & Diagnostics (gabungan diagnostik + klik ke source), 07 Dependency Graph (tree + deteksi cycle), 08 Refactoring (preview rename + import management).
- P1 ✅ Format file aktif terhubung ke GUI (`Ctrl+Shift+F` / Command Palette) memakai `mfmt` dan memuat ulang file.
