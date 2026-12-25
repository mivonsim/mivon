# 2. Prinsip Desain — Mivon HDL

| # | Prinsip | Arti |
|---|---------|------|
| 1 | **SV adalah output, bukan sumber** | Tidak ada cara "menulis SV" di dalam `.mv`. Setiap konstruk `.mv` punya mapping SV yang pasti & deterministik. |
| 2 | **Deterministik** | `.mv` yang sama selalu menghasilkan `.sv`/`.svh` yang byte-identik. Hasil generate boleh di-commit ke repo. |
| 3 | **Zero boilerplate** | Port list, `always_ff` + reset, `generate`/`genvar`, dan `typedef` ditangani bahasa — bukan ditulis tangan. |
| 4 | **Type-check sebelum generate** | Error lebar-bit, arah port, dan sinyal tak dikenal muncul di level `.mv` (diagnostics Mivon), bukan di SV hasil generate. |
| 5 | **Output indah & terbaca manusia** | Emitter menghasilkan SV terindentasi rapi, diberi komentar, siap dibaca/direview manusia (pola Chisel). |
| 6 | **Standar SV 100% valid** | Output bisa masuk tool apa pun (Verilator, VCS, Vivado, Yosys) tanpa modifikasi. |
| 7 | **Satu file `.mv` → satu `.sv` + satu `.svh`** | `.svh` berisi definisi bersama (package/typedef/interface); `.sv` berisi modul/program/class. |
| 8 | **Inkremental & ter-cache** | Hasil generate di-cache MICD; hanya `.mv` yang berubah yang di-reprocess. |

## Implikasi prinsip

- Karena SV adalah output (prinsip #1), konstruk SV yang belum didukung bahasa `.mv`
  dapat disisipkan melalui escape hatch `@sv { ... }` (lihat §06, bab escape hatch).
- Karena type-check di level `.mv` (prinsip #4), semua error E2001–E2014 dan hazard
  E3001–E3006/W3001–W3006 muncul dengan posisi `line:col` di sumber `.mv`, bukan di
  SV hasil generate (lihat `09_semantik_dan_hazard.md`).
- Hasil generate yang deterministik (prinsip #2) memungkinkan commit ke repo dan
  verifikasi CI dengan `mgen --check` (lihat `11_cli_mgen.md`).
