# 11. CLI: `mivon mgen` — Mivon HDL

```shell
mivon mgen counter.mv                       # generate counter.sv + counter.svh
mivon mgen src/ -o build/gen                # semua .mv di src/ → build/gen
mivon mgen types.mv counter.mv tb.mv        # banyak file sekaligus
mivon mgen counter.mv --stdout              # print .sv ke stdout (debug)
mivon mgen counter.mv --check               # exit 1 bila output tidak up-to-date (CI)
mivon mgen counter.mv --package mypkg       # bungkus typedef level file dalam package
mivon mgen counter.mv --svh-only / --sv-only  # (alias: --emit-svh-only / --emit-sv-only)
mivon mgen counter.mv --verbose             # report file yang dihasilkan
mivon mgen counter.mv --no-check            # lewati type-check (konstruk eksternal)
```

Catatan: `<TARGETS>` bersifat wajib pada semua invokasi — `mgen --package mypkg`
tanpa target akan ditolak CLI.

Scan direktori rekursif **melewati** direktori tersembunyi dan direktori
`negative/` (fixture yang sengaja tidak valid), serta file yang namanya diawali
`_`. Konteks gabungan `check_many` dibatasi **per direktori** supaya dua
subdirektori yang sama-sama mendefinisikan nama tipe yang sama tidak saling
menabrak.

## 11.1 `--package <nama>` (F49)

Typedef level file di `.svh` dibungkus dalam
`package <nama>; ... endpackage`, dan `.sv` yang meng-`include` otomatis dapat
`import <nama>::*;`. Tanpa flag, emisi default ($unit) — output lama tak
berubah. Package/interface dari sumber tetap di luar (nama sumber menang).

Demo e2e: `mgen addr_tb.mv --package chip_types` → `.svh` berisi
`package chip_types;` + typedef, `.sv` berisi `` `include `` +
`import chip_types::*;` → `sim` jalan `PKG_TYPE_OK a=42 st=1`.

## 11.2 Integrasi pipeline

- `mivon counter.mv` (F8 ✅): file `.mv` di-transpile **on-the-fly** ke
  buffer (svh + sv digabung, baris `` `include `` di-strip) lalu disuntikkan
  sebagai sumber inline ke pipeline normal — **tanpa menulis file apa pun**.
  Semua flag run (`.mv --top X -T 2000`, `--compile-only`, dst.) berfungsi
  seperti biasa.
  Catatan: bila ada `.mv` di input, jalur **legacy** yang dipakai — `--fast` /
  `--filelist` / auto-fast (>256 KB) di-bypass, karena `run_fast` tidak
  melakukan transpile.
- **Multi-file (F9 ✅)**: `mgen` dan `run` men-transpile SEMUA file `.mv`
  sekaligus dengan **konteks gabungan** — tipe/package/konstanta dari satu
  file terlihat oleh file lain.
- **`.mv` di SEMUA tool (F10 ✅)**: `sim`/`cov`/`elab`/`prof`/`bench`/`lint`/
  `inspect` menerima file `.mv` langsung — di-transpile ke buffer
  inline (svh+sv, tanpa menulis file) via `SessionConfig.inline_sources`,
  lalu pipeline CompileSession normal berjalan. Contoh:
  `mivon sim tb.mv --top tb -T 2000`, `mivon cov tb.mv`, `mivon bench tb.mv`.
  Catatan: tool berbasis buffer — path `.mv` **tidak direkam ke MICD**
  (hash basis buffer vs isi `.mv` di disk berbeda; setiap run di-transpile
  ulang), jalur mmap disk tetap zero-copy (tanpa `to_vec`), dan metrik
  `bench` (baris) dihitung dari buffer hasil transpile agar bermakna.

## 11.3 Struktur implementasi (1 file = 1 tanggung jawab)

```
crates/mivon-mv/src/lib.rs       — root, pipeline: lex → parse → check → codegen
crates/mivon-mv/src/lexer.rs     — tokenizer .mv (gaya lexer SV Mivon, reusable)
crates/mivon-mv/src/ast.rs       — tipe AST .mv (MvModule, MvPort, MvStmt, MvType, ...)
crates/mivon-mv/src/parser/      — parser .mv → MvAst (mod/module/stmt/expr/defs/class)
crates/mivon-mv/src/check/       — type-check & semantic (diagnostics via mivon-core/diagnostics/)
crates/mivon-mv/src/codegen/     — emitter SV (.sv + .svh), indah & deterministik
crates/mivon-mv/src/print.rs     — pretty-print AST .mv
crates/mivon-tools/src/gen.rs    — CLI `mgen` (mengikuti pola tool existing)
```

`mgen` didaftarkan di `src/cli.rs` (`MivonCmd::Gen(MgenArgs)`) dan di-dispatch
di `src/main.rs` — mengikuti pola tool existing (`mfmt`, `melab`, dst.).

## 11.4 Prinsip 1 file = 1 tanggung jawab

Setiap crate dan file sumber memiliki satu tanggung jawab, tidak boleh lebih
dari 1. Monolitik (>1000 LOC dengan banyak tanggung jawab) sedang dipecah
secara iteratif. Backlog prioritas (non-test, >1000 LOC) termasuk
`elaborator/mod.rs`, `cpu/x86.rs`, parser `lib.rs`, dll. Aturan iterasi:
1. Pilih satu file monolitik.
2. Pecah minimal satu tanggung jawab ke submodul.
3. Jalankan `cargo nextest run --workspace --features dev`.
4. Commit + push.
5. Auto-review oleh agent lain.
6. Update daftar backlog.
