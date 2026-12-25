# 10. Emisi Codegen — Aturan Mapping SV

Ringkasan mapping konstruk `.mv` → SV:

| `.mv` | SV |
|-------|----|
| `type X = T` | `typedef T X;` — di `.svh`/package, atau **scope file** bila ditulis di body module (LRM 1800 §23.2.1.2) |
| `packed struct S { ... }` | `typedef struct packed { ... } S;` |
| `enum E { ... }` | `typedef enum logic [..] { ... } E;` |
| `package p { ... }` | `package p; ... endpackage` (`.svh`) — `localparam` ditulis sebelum `typedef` (LRM 1800 §5.6) |
| `module m #(p) { ports }` | `module m #(...) (ports);` (`.sv`); tanpa port → `module m;` |
| `in/out/inout` | `input/output/inout` + tipe |
| `sig : T` | `T sig;` — dimensi unpacked **setelah nama** (`logic [7:0] m [0:3]`, LRM 1800 §7.3) |
| `reg r : T = v` | `T r;` + reset branch di `always_ff` |
| `wire w : T` (F75) | `wire ...;` — net tanpa `bit`/`logic` (`wire w;` / `wire [7:0] w;`, LRM 1800 §6.5). Varian resolution F76: `wand`/`wor`/`tri`/`tri0`/`tri1`/`supply0`/`supply1` (+ alias `triand`/`trior`) |
| `assign y = e` (F75) | `assign y = e;` — continuous assignment (LRM 1800 §10.2) |
| `const C = e` | `localparam C = e;` |
| `seq(clk[,rst][,sync])` | `always_ff @(posedge clk [or negedge rst_n])` |
| `comb { }` | `always_comb begin ... end` |
| `latch { }` | `always_latch begin ... end` |
| `always { }` | `always begin ... end` |
| `initial { }` / `final { }` | `initial begin ... end` / `final begin ... end` |
| `inst m u (...)` | `m (...);` — parameter `#(...)` selalu **sebelum** nama instance |
| `bind t m u (...)` (F78) | `bind t m u (...);` — ikat checker ke target hierarkis (LRM 1800 §23.11) |
| `covergroup cg [@(posedge clk)] { coverpoint [l :] e { bins n = {...} } }` (F81) | `covergroup cg ...; l: coverpoint e {...} endgroup` — functional coverage (LRM §19) |
| `for i in A..B` (module body) | `generate for (genvar i = A; i < B; i = i + 1) begin : gen_i` |
| `case (e) { v: {...} default: {...} }` (module body, F79) | `generate case (e) v: begin : gen_case ... endcase` — multi-label + `casez`/`casex` |
| `for i in A..B step 2` (module body, F41) | `generate for (genvar i = A; i < B; i = i + 2) begin : gen_i` |
| `use pkg::*` | `import pkg::*;` di **scope file**, sebelum deklarasi module (LRM 1800 §26.3) |
| `interface i { }` | `interface i; ... endinterface` (`.svh`) |
| `class c ...` | `class c ... endclass` (`.sv`) |
| `fork { ... } { ... } join / join_any / join_none` | `fork begin ... end begin ... end join[_any\|_none]` |
| `foreach (arr[i]) { ... }` | `foreach (arr[i]) begin ... end` |
| `await all` / `wait fork` (F45) | `wait fork;` — tunggu semua child fork proses ini |
| `stop fork` / `disable fork` (F45) | `disable fork;` — terminasi semua child fork proses ini |
| `label : { ... }` (F47) | `begin : label ... end` — blok bernama, target `stop <label>` |
| `override x = v` / `restore x` (F46) | `force x = v;` / `release x;` — fault injection testbench 1:1 |
| `assert (c) A else B` | `assert (c) A; else B;` — branch pass diakhiri `;` (LRM 1800 §20.11) |
| `assert property (...)` (module item) | `assert property (...);` apa adanya (LRM 1800 §14) |
| `assume (c) A else B` (F66) | `assume (c) A; else B;` — mirror `assert` (LRM 1800 §20.11) |
| `assume property (...)` (F66, module item) | `assume property (...);` — mirror `assert property` (LRM 1800 §14) |
| `cover (c) [A]` (F69) | `cover (c) A;` — tanpa `else` (tak ada cabang gagal) |
| `cover property (...)` (F69, module item) | `cover property (...);` — mirror `assert property` (LRM 1800 §14) |
| `case (e) inside { ... }` (F70) | `case (e) inside ... [lo:hi] ...` — label nilai + rentang |
| `$stop` | `$stop;` — suspend simulasi (LRM 1800 §20.8), dalam CLI non-interaktif berperilaku seperti `$finish` |
| `@sv { ... }` (F40) | emisi isi SV **verbatim** — escape hatch utk konstruk SV yang belum didukung bahasa; isi diambil mentah dari source (isolasi dari lexer .mv), type-check dilewati |

## 10.1 Isi `.svh` vs `.sv`

- **`.svh`**: header + `include guard`, `package`, `typedef` (alias/struct/enum),
  `interface`, konstanta level file. HANYA digenerate bila file punya definisi
  bersama (package/typedef); file tanpa keduanya tidak menghasilkan `.svh`
  dan `.sv`-nya tidak meng-`include` apa pun.
- **`.sv`**: `module`, `program`, `class`, function/task level file.
  Jika `.mv` menggunakan tipe dari package, `.sv` diawali
  `` `include "xxx.svh" ``.

## 10.2 Penamaan

- Nama identifier dipertahankan 1:1 (`.mv` → SV identik).
- Sinyal internal hasil *desugaring* (mis. label generate) memakai awalan
  `gen_`/`__mv_` yang tidak bentrok dengan nama user.
- Tidak ada penyingkatan; output mengutamakan keterbacaan.
- Module tanpa port → `module tb;` (bukan `module tb (\n\n);`).

## 10.3 Kepatuhan LRM 1800 pada output `mgen` (F57–F65)

Audit output `mgen` terhadap iverilog (`-g2012`) dan verilator
(`--lint-only --timing`) menemukan 9 kelas SV yang **ditolak tool EDA**
(sebelumnya lolos karena parser SV Mivon terlalu longgar). Semuanya diperbaiki
di sisi backend `.mv`; tidak ada perubahan semantik simulasi.

| Fase | Temuan (apa yang ditolak tool) | Perbaikan |
|------|-------------------------------|-----------|
| F57 | `use pkg::*` → `import` di body module, padahal ANSI port list di-resolve di enclosing scope → iverilog `syntax error`, verilator `Cannot find file containing interface: 'State'` | import di-emit di **scope file** sebelum deklarasi module |
| F58 | typedef yang ditulis di body module tapi dipakai di port list module yang sama → `output Word8 v` tak ter-resolve | typedef lokal module di-hoist ke scope file, didedup |
| F59 | `emit_type` menaruh dimensi unpacked **sebelum** nama → `logic [7:0] [4] fa;` (class field, interface `sig`) = syntax error (LRM 1800 §7.3) | pakai `emit_signal_decl`/`emit_signal_decl_multi` di `codegen/defs.rs` |
| F60 | dua blok generate dengan label sama (`gen_i`) → `'gen_i' has already been declared` (§27.6) | `codegen::GenLabels` uniquifier deterministik (`gen_i`, `gen_i_1`, `gen_j`, `gen_cond`, `gen_cond_else`) |
| F61 | `enum(W)` dengan `W` = konstanta package di-emit **sebelum** `localparam W` → forward reference | `emit_package` menulis konstanta lebih dulu, baru typedef (§5.6) |
| F62 | `assert (c) $info(..) else $error(..)` tanpa `;` sebelum `else` → `unexpected else, expecting ';'` (§20.11) | branch pass diakhiri `;` pada emit single-line |
| F63 | `assert property` di dalam `initial`/`always` → `Procedural concurrent assertion … inside always` (§14/§16.14.6) | `MItem::AssertProperty` — concurrent assertion jadi module item; parser tolak immediate-assert di level module |
| F64 | override parameter di-emit setelah nama instance (`mod inst #(...)`) → `syntax error, unexpected '#'` | selalu di-emit **sebelum** nama (`emit_inst`); `.mv` menerima kedua urutan |
| F65 | `uint[8]` diartikan array 8×32-bit (`logic [31:0] x [0:7]`) sehingga `x <= 0` tak berguna | `uint[N]`/`int[N]` = vektor **lebar N** (§4.1); konteks `check_many` dikelompokkan per direktori |

**Bug mivon utama yang ditemukan & diperbaiki:** parser SV Mivon terlalu longgar dan **diam-diam** membuang deklarasi:
- `logic [7:0] [4] fa;` (dimensi unpacked salah tempat) → `parse_decl_names`
  mengembalikan NOL nama, deklarasi diterima sebagai no-op, sinyal `fa` tak
  pernah ada tanpa diagnostic apa pun (silent miscompilation). Sekarang
  ditolak dengan pesan yang menyebut LRM 1800 §7.3.
- Jalur class menelan error deklarasi (`Err(_) => skip_until_semi_or_end()`),
  membuat field hilang dari design. Sekarang dipropagasi.
- `parse_extra_packed_dims` "konsumsi dan buang" bentuk non-range di posisi
  packed_dimension. Sekarang ditolak eksplisit.
