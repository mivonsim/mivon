# 7. Testbench (initial / final / assert) — Mivon HDL

## 7.1 Stimulus

```mv
module tb_counter {
    sig clk, rst_n : bit
    sig state      : traffic_pkg::State
    sig red, green, yellow : bit
    inst traffic u (.clk, .rst_n, .state, .red, .green, .yellow)

    initial {
        clk = 0
        rst_n = 0
        #20
        rst_n = 1
        repeat (200) @(posedge clk)
        assert (yellow == 1) $info("yellow detected") else $fatal("no yellow")
        $finish
    }

    initial {
        clk = 0
        forever #5 clk = ~clk
    }
}
```

Sinyal testbench memakai `sig`, bukan `in`. Port `in` di `.mv` meantinya
"di-drive dari luar", dan checker mengizinkan testbench me-drive-nya (§9,
E2003), tetapi SV hasil generate jadi `input` yang ditulis dari `initial` —
ditolak verilator (`Assigning to input/const variable`). `sig` aman di kedua
dunia.

## 7.2 Assertion, Assumption & Cover (`assert` / `assume` / `cover`)

```mv
// immediate — di dalam blok prosedural (initial/always/seq/comb/...)
assert (count <= 99) $info("count ok") else $error("count overflow")
assume (req == 0) $info("idle") else $error("req saat reset")
cover (state == DONE) $info("done covered")

// concurrent — UTAMA di LEVEL MODULE (bukan di dalam initial/always)
assert property (@(posedge clk) enable |-> count == $past(count) + 1)
assume property (@(posedge clk) req |-> ack)
cover property (@(posedge clk) state == DONE)
```

Bentuk `assert/assume/cover property` juga sah di DALAM blok prosedural
(statement-level, di-emit di tempatnya).

Emisi ke SV:

```systemverilog
// immediate — branch pass adalah STATEMENT (LRM 1800 §20.11) jadi WAJIB
// diakhiri `;` sebelum `else` (berlaku untuk `assert` DAN `assume`;
// `cover` tanpa `else`):
assert (count <= 99) $info("count ok"); else $error("count overflow");
assume (req == 0) $info("idle"); else $error("req saat reset");
cover (state == DONE) $info("done covered");

// concurrent — module item, di-emit apa adanya di body module:
assert property (@(posedge clk) enable |-> count == $past(count) + 1);
assume property (@(posedge clk) req |-> ack);
cover property (@(posedge clk) state == DONE);
```

Dua aturan LRM yang ditegakkan:

- **LRM 1800 §20.11** — `assert (c) A else B` mensyaratkan `A` berupa
  *statement*, jadi harus diakhiri `;`. Tanpa itu output
  `assert (c) $info("x") else $error("y");` ditolak verilator
  (`syntax error, unexpected else, expecting ';'`). Berlaku identik untuk
  `assume (c) A else B`. Action berbentuk blok
  (`begin … end`) sudah membawa `;` sendiri lewat statement di dalamnya.
  Berlaku identik untuk `assume`; `cover` tidak memakai `else` sama sekali
  (parser menolak `else` setelah `cover` dengan pesan jelas).
- **LRM 1800 §14** — `assert property` adalah *concurrent assertion*, yaitu
  **module item**, bukan statement prosedural. Sama untuk `assume property`
  dan `cover property`. Menuliskannya di dalam `initial`/`always` menghasilkan
  SV yang ditolak tool
  (`Procedural concurrent assertion … inside always`, IEEE 1800-2017
  §16.14.6). Parser `.mv` menolak `assert`/`assume`/`cover` immediate di level
  module dengan pesan yang mengarahkan ke dua bentuk yang benar di atas.

**Implementasi (F6):**
- `assert (cond) pass else fail` di-emit satu baris bila pass/fail statement
  sederhana (`assert (c) $info(...); else $fatal(...);`); blok multi-baris
  tetap di-emit `begin...end`.
- `assert property (...)` — body dipertahankan **raw** (teks persis di antara
  `(` dan `)`, termasuk parens) karena berisi operator SVA (`|->`, `##`,
  `[*]`) yang bukan token `.mv`. Emisi: `assert property {raw};` sebagai
  **module item** (LRM 1800 §14).
- `$finish`/`$stop`/`$exit`/`$display`/`$sformat`/`$info`/`$error`/`$fatal`/`$past` di-lex
  sebagai identifier `$nama` → statement/ekspresi biasa (`$finish;`, `$stop;`,
  `$exit;`, `$display(...);`, `$sformat(...);`). `$stop` (IEEE 1800-2017 §20.8) dalam konteks
  non-interaktif CLI berperilaku seperti `$finish`: menghentikan simulasi dengan
  exit code 0. `$exit` (IEEE 1800-2017 §20.8) segera menghentikan simulasi
  tanpa menjalankan `final` block, berbeda dengan `$finish`.
  `$sformat` (IEEE 1800-2017 §20.9) memformat string dengan argumen seperti
  `$display` dan mengembalikan hasil sebagai logic vector, cocok untuk
  penetapan ke signal (`s = $sformat("nilai=%0d", x)`).
- **$fgetc** (IEEE 1800-2017 §20.9) membaca satu karakter dari file handle
  yang dibuka dengan `$fopen`, mengembalikan nilai karakter sebagai integer
  0-255, atau 0xFFFFFFFF (-1) untuk EOF:
  `c = $fgetc(fd)`.
- **$fgets** (IEEE 1800-2017 §21.6) membaca satu baris dari file handle
  ke variabel string, termasuk newline (dicabut untuk kompatibilitas
  string Verilog). Mengembalikan jumlah karakter yang dibaca (sebagai
  fungsi) atau diabaikan (sebagai statement):
  `n = $fgets(str, fd)` atau `$fgets(str, fd);`.
- **$fprintf** (IEEE 1800-2017 §21.6) menulis format ke file handle,
  mirip `$fwrite` tetapi selalu menambahkan newline di akhir:
  `$fprintf(fd, "value=%0d\n", x)`. Mendukung specifier format
  `%d`, `%h`, `%b`, `%s`, `%c`, dst. sama seperti `$display`.
- **$test$plusargs / $value$plusargs** (IEEE 1800-2017 §21.9) membaca
  plusarg dari command line (`mivon sim ... --plusarg NAME=VALUE`).
  `$test$plusargs("+name")` mengembalikan 1 jika plusarg `name` ada,
  0 jika tidak. `$value$plusargs("+name=%d", sig)` menuliskan nilai
  plusarg `name` ke signal `sig` (format `%d`/`%h`/`%b`/`%s`). Pattern
  ditulis dengan awalan `+`, mis. `+seed=%d`.
- **$readmemh / $readmemb** (IEEE 1800-2017 §20.9) memuat isi memori dari file
  eksternal. `$readmemh` membaca nilai heksadesimal, `$readmemb` membaca
  nilai biner. Sintaks:
  `$readmemh("file.hex", mem_array [, start_addr [, end_addr]])`
  atau `$readmemb("file.bin", mem_array [, start_addr [, end_addr]])`.
  Contoh: `$readmemh("data.hex", mem);` memuat baris-baris heksadesimal
  dari `data.hex` ke array memori `mem` dimulai dari indeks 0.
- **$scale (F86 ✅)** — mengembalikan timescale multiplier sebagai real
  (IEEE 1800-2017 §20.17). Untuk `` `timescale 1ns/1ps ``, mengembalikan
  `1e-9`. Digunakan untuk konversi waktu antar skala yang berbeda:
  `t_sekon = t_sim * $scale()`.
- **$expect (F85 ✅)** — concurrent assertion statement prosedural
  (LRM 1800-2017 §16.14): `expect property (prop) [pass] [else fail]`. Dieksekusi
  sebagai pernyataan prosedural di dalam `initial`/`always`/`seq`. Properti
  di-emit **raw** (teks persis antara `(` dan `)`) karena berisi operator SVA
  (`|->`, `##`, `[*]`) yang bukan token `.mv`. Contoh:
  `expect property (@(posedge clk) req |-> ##[1:5] ack) $info("OK") else $error("FAIL");`
- **Severity tasks (F14 ✅)**: `$info`/`$warning`/`$error`/`$fatal`
  dieksekusi simulator dengan format `$display`-style: `$info`/`$warning`/
  `$error` mencetak (`Info:`/`Warning:`/`Error:`) dan simulasi lanjut;
  `$fatal` mencetak `Fatal:` lalu menghentikan simulasi SEKETIKA
  (statement setelahnya tidak dieksekusi; `final` block tetap berjalan).
- **Ringkasan & exit code (F15 ✅)**: tiap panggilan severity dihitung;
  di akhir sim `── Severity Summary ──` dicetak (hanya bila ada

## 7.3 SVA Edge Detector Functions (`$rose`, `$fell`, `$stable`, `$changed`, `$inverted`)

Edge detector (IEEE 1800 §16.11) merupakan *system function* yang terdeteksi
di dalam ekspresi sequence SVA (concurrent assertion). Digunakan untuk
mendeteksi transisi nilai sinyal di tepi clock:

| Fungsi | Arti |
|--------|------|
| `$rose(x)` | `x` mengalami rising edge (0→1, x/z→1) sejak evaluasi terakhir |
| `$fell(x)` | `x` mengalami falling edge (1→0, 1→x/z) sejak evaluasi terakhir |
| `$stable(x)` | `x` tidak berubah nilai sejak evaluasi terakhir |
| `$changed(x)` | `x` berubah nilai sejak evaluasi terakhir |
| `$inverted(x)` | `x` terbalik (0→1, 1→0, x→z, z→x) sejak evaluasi terakhir |

Contoh penggunaan dalam `assert property`:

```mv
// Edge detector sebagai sequence dasar
assert property ($rose(a) |-> b)
assert property ($fell(a) |-> !b)
assert property ($stable(clk))
cover property ($changed(data))

// Edge detector di dalam implikasi yang lebih kompleks
assert property (@(posedge clk) $rose(req) |-> ##[1:2] ack)
```

Edge detector juga bisa dipakai sebagai ekspresi biasa di dalam blok
prosedural (`always`/`seq`/`comb`):

```mv
seq(clk, rst_n) {
    if ($rose(a))   flag_rose <= 1
    if ($fell(a))   flag_fell <= 1
}
```

Emisi ke SV: `$rose(a)`, `$fell(a)`, `$stable(a)`, `$changed(a)`,
`$inverted(a)` — di-emit apa adanya sebagai system function call.

Catatan: `$rose`/`$fell`/`$stable`/`$changed`/`$inverted` di-lex sebagai
`Tok::Ident("$nama")` (karena `$` boleh menjadi bagian identifier dalam
`.mv`), bukan `Tok::Dollar`. Ini tidak memengaruhi output SV — `$` tetap
dicantumkan saat di-emit.
  warning/error/fatal). `$fatal` membuat CLI `sim`/`run` keluar dengan
  status non-zero (setara assertion failed); `$error`/`$warning` hanya
  menambah counter dan tidak mengubah exit code.
- **UVM severity (F16 ✅)**: macro `uvm_info`/`uvm_warning`/`uvm_error`/
  `uvm_fatal` di `uvm_macros.svh` kini meng-emit `$info`/`$warning`/
  `$error`/`$fatal` (bukan `$display`+`$finish`) → format UVM standar
  (`Info: UVM_INFO <id>: <msg>`), masuk Severity Summary, `uvm_fatal`
  menghentikan sim seketika + exit code non-zero.

## 7.3 Program block

```mv
program test_runner {
    initial {
        run_test("my_test")
    }
}
```

Emisi: `program test_runner; ... endprogram`.

## 7.4 Functional coverage (F81)

```mv
covergroup cg @(posedge clk) {
    coverpoint x {
        bins lo = {0, 1}
        bins hi = {[2:10]}
    }
    coverpoint cp : x + 1 {
        bins any = {0}
    }
}
```

Aturan (LRM 1800 §19):
- `covergroup <nama> [@(posedge|negedge <sig>)]` di level module; tanpa
  event = sampling via `sample()` eksplisit.
- `coverpoint [label :] <expr> { bins ... }` — label SELALU di-emit di SV
  (parser SV melewatkan coverpoint tak berlabel diam-diam): auto dari ident
  expr (`x` → `x`), eksplisit untuk expr kompleks.
- `bins <nama> = {v, [lo:hi], ...}` — nilai & rentang (bentuk `InsideItem`
  F70); `{}` kosong diizinkan (diteruskan ke elaborator).
- Check: sinyal event + expr coverpoint + isi bins dikenal (E2001, posisi
  baris `covergroup`).
- Engine mivon men-sample otomatis tiap edge (`covergroup_percent` > 0
  tanpa `sample()`); tool EDA menolak `covergroup` (iverilog: tak dukung,
  verilator: `UNSUPPORTED`) — limit tool.
- Migrasi: `covergroup`/`coverpoint`/`bins` kini reserved — tak bisa jadi
  nama sinyal/identifier (seperti `cover`/`assert` sebelumnya).
