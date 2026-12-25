# 9. Semantik & Type-Check — Mivon HDL

Semua type-check dilakukan **SEBELUM emisi** (MIVON-HDL.md §9, prinsip desain
#4). Error muncul di level `.mv`, bukan di SV hasil generate.

## 9.1 E20xx — Type-check errors

Semua kode berposisi (`line:col`) dan memakai kurung `[E20xx]` konsisten.

| Check | Contoh error |
|-------|--------------|
| Sinyal tak dikenal | `E2001: undefined signal 'foo'` |
| Lebar bit tidak cocok (assignment) | `E2002: width 8 to 16-bit signal 'count'` |
| Arah port tidak valid | `E2003: cannot drive input port 'clk'` |
| `<=` di luar `seq` / `=` di dalam `seq` | `E2004: non-blocking assign only in seq` |
| Tipe tak dikenal | `E2005: unknown type 'Foo'` |
| Konstanta overflow | `E2006: literal 256 exceeds 8-bit` |
| Duplikasi nama | `E2007: signal 'x' already declared` |
| Isi `.mvh` bukan definisi bersama | `E2008: file .mvh hanya berisi typedef/package/interface` |
| `break`/`continue` di luar loop | `E2009: break/continue hanya boleh di dalam loop` |
| Assign ke `parameter`/`const` | `E2010: 'WIDTH' adalah konstanta — tidak bisa di-assign` |
| Jumlah argumen call ≠ tanda tangan | `E2011: function 'scale' menerima 3 argumen — taksonya 1..2` |
| Perbandingan unsigned selalu salah | `E2012: operand 'u' UNSIGNED — nilai unsigned selalu >= 0` |
| Label `case` duplikat | `E2013: label case '#0' duplikat — branch ini tak akan pernah dieksekusi` |
| Kondisi generate tak konstan | `E2014: kondisi generate-if harus konstan (parameter/konstanta)` |

Semantik implementasi (`crates/mivon-mv/src/check/`, Fase 4):
- **E2002** di-trigger hanya saat RHS **lebih lebar** dari LHS (risiko
  truncation). Widening (RHS lebih sempit) diizinkan — zero/sign extension aman.
- **E2003** hanya ditegakkan di module **DUT** (tanpa blok `initial`/`final`).
  Module testbench boleh me-drive port `in`.
- **E2001/E2005 konservatif**: package/tipe/function yang tidak didefinisikan di
  file yang sama dianggap **eksternal** (file `.mv` lain) → dilewati, bukan error.
- **Tipe UVM bawaan (F72)**: 31 kelas `uvm_*` yang dikenal engine (`UVM_KNOWN_TYPES`)
  sah sebagai tipe deklarasi tanpa definisi lokal. Typo (`uvm_sequncer`) tetap
  E2005; sinyal tak dikenal tetap E2001.
- `port` + `reg`/`sig` dengan nama sama diizinkan (reg implementasi port output).
- **E2010 (lvalue)**: `parameter` module dan `const` module adalah konstanta
  waktu-elapsi — LRM 1800 §6.20 menyatakan menulisnya "shall be illegal".
- **E2011 (arity)**: jumlah argumen saat pemanggilan harus antara jumlah argumen
  wajib dan total (argumen ber-`default` boleh dilewati dari belakang).
- **E2012 (signedness)**: `logic`/`bit` unsigned kecuali ditandai `signed`;
  `int`/`byte`/`shortint`/`longint` signed; `uint`/`ulongint` unsigned; enum
  unsigned (LRM 1800 §6.2.1 + §6.9). Begitu satu operand unsigned, seluruh
  perbandingan jadi unsigned (LRM 1800 §11.8.2) — sehingga `u < 0` dan
  `u < 256` (untuk `logic[7:0]`) selalu `false`. Pola seperti ini ditolak
  karena menghasilkan bug senyap. `==`/`!=` TIDAK dilaporkan: `u == 0xFF`
  tetap benar untuk nilai unsigned.
- **E2013 (label `case`)**: label duplikat membuat branch kedua tak pernah
  dieksekusi. Konstanta yang bernilai sama dihitung sama (`2'd0` == `0` ==
  `8'h0`). Kelengkapan `default` SENGAJA tidak dipaksa — pada `casez`/`casex`
  pola tanpa-`default` itu idiom dekoder yang wajar.
- **Lebar enum sinkron dengan emisi**: `enum` 3 anggota di-emit
  `logic [1:0]` = 2 bit, jadi checker juga menghitung 2 (`enum_width`), bukan
  MSB-nya saja.
- **Lebar part-select** = argumen lebarnya (LRM 1800 §11.8.2), bukan
  `from..from+width` seperti range select.
- **Posisi `line:col` (F11)**: SEMUA error type-check kini berposisi — AST
  membawa span dari parser, dan `mgen`/`run` menampilkan snippet source +
  caret menunjuk kolom persis (gaya rustc).
- Escape hatch: `mgen --no-check` untuk konstruk eksternal yang belum dipahami
  checker.
- **Mode batch (F9)**: `mgen a.mv b.mv` / `mivon a.mv b.mv` memakai
  `check_many` — konteks GABUNGAN (tipe/package/konstanta dari semua file),
  sehingga `use pkg::*` antar-file lolos.

## 9.2 Bentuk diagnostics

`mivon-mv` sengaja **nol dependensi** (`Cargo.toml`: std only) supaya crate
bahasa bisa dipakai tanpa menarik seluruh toolchain. Karena itu diagnostics
`.mv` berupa `MvError { line, col, msg }` sendiri dengan teks
`[E20xx] pesan` + baris sumber & caret lewat `mv::format_error()` — **bukan**
`Diagnostic` dari `crates/mivon-core/src/diagnostics/`. Konsekuensinya: belum
ada kode warna di dalam pesan `.mv` (CLI membungkus dan mewarnai sendiri),
dan baris pertama pesan tetap polos.

Teks `E2001`–`E2009` adalah kode **stabil** yang dipakai pesan, selalu dengan
awalan `[E20xx]` dan posisi `line:col` (F11 — semua error bawa posisi sejak
refactor posisi diagnostic).

## 9A. Static Analysis & RTL Hazard Checker (bawaan, E30xx/W3xxx)

> **Status:** aktif bawaan sejak versi ini — **bukan** subcommand/tool terpisah.
> Berjalan OTOMATIS di setiap `check`/`check_many` (sebelum codegen), untuk
> `.mv` DAN `.mvh`, single-file maupun batch lintas-file. Tidak ada flag
> aktivasi; satu-satunya escape hatch adalah `--no-check` (melewati E20xx
> SEKALIGUS E30xx/W3xxx — untuk konstruk eksternal yang belum dipahami
> checker).

Motivasi (prinsip desain #4, diperkeras gaya Rust): penyakit khas `.sv`/`.svh`
— multi-driver, latch tak disengaja, combinational loop, output mengambang,
reset async tanpa cabang reset, CDC — **wajib** tertangkap di level `.mv`/`.mvh`
dengan posisi `line:col` + snippet + caret (`mv::format_error`), bukan di SV
hasil generate. Ini **bukan linter biasa** (`mlint` tetap ada sebagai tool
pasif); ini gate blokir emisi.

### 9A.1 Error keras (E30xx) — blokir emisi

| Kode | Nama | Pasti bug bila | Contoh `.mv` ditolak |
|------|------|----------------|----------------------|
| E3001 | multi-driver | sinyal/var `sig`/`reg` (bukan net `wire`/`wand`/`wor`/`tri*`) di-drive dari >1 sumber prosedural (`seq`/`comb`/`always`/`latch`/`assign` kontinu/`force` dihitung 1 sumber; driver dari `initial`/`final` tidak dihitung — stimulus sekali-jalan) | `seq(clk){q<=1}` + `comb{q=2}` → `[E3001] sinyal 'q' di-drive 2 sumber` |
| E3002 | latch tak disengaja | `comb` berisi `if` tanpa `else`, atau `case` tanpa `default`, yang meng-assign sinyal TAK TERCOVER default-assignment tak-bersyarat (inferensi latch di SV) | `comb { if (en) { q = d } }` → `[E3002] comb tanpa else/default meng-infer latch` |
| E3003 | combinational loop | `assign y = ...y...` (self-reference) atau `comb`/`always` membaca LHS-nya sendiri (`y = y & a`, `q++`; perbandingan level field: `awready = awvalid` dan rakitan `p = {p.a,p.b}` sah) | `assign y = y & 1` → `[E3003] combinational loop pada 'y'` |
| E3004 | output mengambang | port `out` DUT (module tanpa `initial`/`final`) tidak pernah di-assign di mana pun | `out q : logic[7:0]` tanpa driver → `[E3004] output 'q' tidak pernah di-drive` |
| E3005 | reset async tanpa cabang | `seq(clk, rst)` async (2 argumen) tapi body tidak menyebut sinyal reset sama sekali | `seq(clk, rst_n) { count <= count + 1 }` → `[E3005] reset 'rst_n' tak pernah ditangani` |
| E3006 | clock di-drive logika | clock `seq` (full path: `clk`, `iface.clk`) di-assign di `comb`/`always`/`latch`/`force`/`assign` (`initial`/`final` dikecualikan — clock-gen idiomatik) | `comb { clk = en & clk_in }` → `[E3006] clock 'clk' di-drive logika` |

Aturan:
- Net resolution (`wire`/`wand`/`wor`/`tri`/`tri0`/`tri1`/`supply0`/`supply1`)
  DIKECUALIKAN dari E3001 (multi-driver adalah semantiknya, LRM 1800 §6.5).
- Cabang generate eksklusif (then vs else, item `case` berbeda) TIDAK dihitung
  multi-driver — hanya satu yang survive elaborasi. `GenFor` tidak eksklusif.
- Field interface di-track per-field (`pkt.valid` ≠ `pkt.addr`; clock
  `iface.clk` ≠ field `iface.awready`) — E3001/E3003/E3006.
- Testbench (module ber-`initial`/`final`) DIKECUALIKAN dari E3004
  (stimulus boleh parsial; DUT saja yang wajib penuh). E3001 TIDAK butuh
  pengecualian TB lagi karena driver `initial`/`final` memang tidak dihitung.
- Modul stub tanpa driver sama sekali (pola uji port-only) dan modul memuat
  `@sv` verbatim (driver tersembunyi) DIKECUALIKAN dari E3004; `@sv` juga
  menonaktifkan W3003/W3004 (bacaan tak terlihat checker).
- `latch { }` eksplisit bukan E3002 (niat terdokumentasi); idiom
  default-assignment (`q = 0; if (en) { q = d }`) juga bukan E3002.
- `force` dihitung driver E3001 (override fault-injection); pola `force` +
  `assign` di DUT ditolak, di TB lolos karena driver `initial` tak dihitung.
- Slice/bit-select berbeda dari sinyal sama (`q[7:4]` vs `q[3:0]` dari dua
  blok) TETAP E3001 — tool EDA mayoritas menolaknya sebagai multi-driver.
- Posisi: E3001 di driver kedua (urutan sumber, key di-sort deterministik),
  E3002/E3003 di statement pelanggar, E3004 di deklarasi port, E3005 di spec
  `seq`; format `[E30xx] pesan — di 'module'`, fail-fast (error pertama
  menang, sama seperti E20xx). Urutan: E20xx dulu, baru E30xx.

### 9A.2 Warning potensi (W3xxx) — tetap generate + ringkasan akhir

| Kode | Nama | Potensi bila | Contoh |
|------|------|--------------|--------|
| W3001 | CDC | >1 domain clock berbeda (`seq(clk_a)` + `seq(clk_b)`) dalam 1 module | `seq(clk_a){...}` + `seq(clk_b){...}` → sinkronisasi belum terlihat |
| W3002 | async-reset perlu sync-release | ada `seq(clk, rst)` async | ingatkan synchronizer + deassert sync |
| W3003 | sinyal tak dibaca | `sig`/`reg`/`wire` internal di-assign tapi tak pernah dibaca (init/coverpoint/specify/body func-task dihitung dibaca) | typo / logika mati |
| W3004 | sinyal tak di-drive | `sig`/`reg`/`wire` internal dibaca tapi tak pernah di-assign (selain port) | lupa stimulus / koneksi |
| W3005 | `case` tanpa `default` di `seq` | bukan latch (seq aman), tapi rawan X-propagation / coverage | sarankan `default` |
| W3006 | kedalaman `if` ekstrem | nesting `if` >4 di satu rantai (sulit timing/coverage) | refaktor ke `case` |

Aturan:
- Warning TIDAK memblokir emisi. `TranspileResult.warnings: Vec<MvWarning>`
  selalu terisi; `mgen` + `run`/semua tool inline mencetak tiap warning
  (`warning[W3xxx] path:line:col: pesan` + snippet + caret ke stderr) +
  ringkasan `── hazard: N warning ──` bila N>0.
- `MvWarning { line, col, code, msg }` nol-dependensi (seperti `MvError`),
  `format()` = `line:col: [W3xxx] pesan`.
- Duplikat warning sama (kode+baris) di-dedup; urutan deterministik (urutan
  deklarasi module, lalu kode).
- `--no-check` melewati warning juga (hindari false positive di konstruk
  eksternal).

## 9A.3 Implementasi (1 file = 1 tanggung jawab)

```
crates/mivon-mv/src/check/hazard.rs — error E30xx + warning W3xxx (AST-only,
                                        tanpa elaborasi, konservatif)
crates/mivon-mv/src/lib.rs          — MvWarning + TranspileResult.warnings +
                                       pengisian bawaan di semua transpile_*
crates/mivon-tools/src/gen.rs       — cetak warning bawaan (stderr, bukan flag)
crates/mivon-tools/src/lib.rs       — transpile_mv_to_inline teruskan warning
src/main.rs                         — run on-the-fly cetak warning bawaan
```

## 9B. Batasan & Known Issues

| # | Batasan | Detail | Workaround |
|---|---------|--------|------------|
| 1 | Diagnostics terpisah dari `mivon-diag` | `MvError`/`MvWarning` di `mivon-mv` adalah tipe sendiri (nol dependensi), bukan `Diagnostic` dari `crates/mivon-diag`. Tidak ada kode warna internal di pesan `.mv` — CLI membungkus dan mewarnai sendiri. | Gunakan `mgen`/`run` yang sudah mewarnai output error. |
| 2 | `program`/`class` bukan keyword token | Di-lex sebagai `Tok::Ident`, bukan token khusus. Rawan jika identifier bernama `program`/`class` muncul di konteks lain. | Hindari nama `program`/`class` sebagai identifier di luar konteks deklarasi. |
| 3 | `raw_slice` byte/char offset | `line_starts` pakai offset byte (`char_indices`), sedangkan `col` lexer per karakter. Untuk baris dengan karakter multi-byte sebelum titik potong, offset bisa meleset. | `.mv` praktis selalu ASCII — tidak terjadi dalam penggunaan normal. |
| 4 | E2001/E2005 konservatif | Tipe/fungsi yang tidak didefinisikan di file sama dianggap eksternal (file `.mv` lain) → dilewati, bukan error. Deteksi kesalahan baru muncul saat simulasi atau di tool EDA. | Pastikan semua file `.mv` di-transpile bersama (batch) agar tipe lintas-file ter-resolve. |
| 5 | Validasi class konservatif | `this`/`super`/nama method di class tidak divalidasi (konservatif). Panggilan method tak dikenal di class diperbolehkan, bisa lolos type-check lalu gagal di simulator. | Deklarasikan semua method sebelum pemanggilan; gunakan `--no-check` hanya untuk konstruk eksternal. |
| 6 | `thread_local!` TYPE_MAP di codegen | Map typedef untuk resolusi cast disimpan di thread-local. Aman per-thread, tapi tidak ideal jika beberapa pemanggilan codegen terjadi dalam satu thread tanpa isolasi. | Setiap pemanggilan `generate_*` menimpa TYPE_MAP sebelum emisi — aman untuk penggunaan normal. |
| 7 | Resolusi tipe lintas-file dalam generate block | `collect_local_typedefs` menganggap semua typedef lokal module sebagai "own" untuk seluruh file, termasuk di dalam generate block. Bisa menghasilkan `include` palsu atau melewatkan include yang diperlukan. | Hindari definisi typedef dengan nama sama di generate block dan file lain. |
| 8 | `queue` sebagai port module | iverilog tidak mendukung queue sebagai port module — batasi queue ke variabel lokal di TB, atau gunakan verilator untuk modul ber-port queue. | Keterbatasan iverilog, bukan bug generasi. `mivon sim` mendukung queue penuh. |
| 9 | `case` tanpa `default` di `comb` → E3002 | `comb` berisi `if` tanpa `else`, atau `case` tanpa `default`, yang meng-assign sinyal → inferred latch di SV. | Tambahkan `default` di `case` atau `else` di `if`, atau gunakan `latch { }` eksplisit bila niatnya latch. |
