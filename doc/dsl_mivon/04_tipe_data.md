# 4. Tipe Data — Mivon HDL

## 4.1 Tipe dasar

| `.mv` | Arti | Emisi SV |
|-------|------|----------|
| `bit` | 1-bit, 2-state | `bit` |
| `logic` | 1-bit, 4-state | `logic` |
| `logic[N]` | vektor N-bit `[N-1:0]` | `logic [N-1:0]` |
| `logic[MSB:LSB]` | vektor range eksplisit | `logic [MSB:LSB]` |
| `signed logic[N]` | vektor signed | `logic signed [N-1:0]` |
| `int` | 32-bit signed | `int` |
| `uint` | 32-bit unsigned | `logic [31:0]` |
| `int[N]` | vektor **signed N-bit** | `logic signed [N-1:0]` |
| `uint[N]` | vektor **unsigned N-bit** | `logic [N-1:0]` |
| `longint` / `ulongint` | 64-bit | `longint` / `longint unsigned` |
| `shortint` | 16-bit | `shortint` |
| `byte` | 8-bit signed | `byte` |
| `real` | f64 | `real` |
| `shortreal` | f32 | `shortreal` |
| `time` | 64-bit time | `time` |
| `string` | string | `string` |

Aturan:
- `logic[N]` adalah **unsigned**; gunakan `signed logic[N]` bila perlu.
- `N` bisa konstanta/parameter/ekspresi const-foldable: `logic[WIDTH-1:0]`.
- `int[N]` / `uint[N]`: angka di dalam kurung menentukan **LEBAR** (gaya DSL,
  seperti `u8`/`u16` di Go atau Rust) — BUKAN jumlah elemen.
  `uint[8]` = vektor unsigned 8-bit, sama seperti `logic[8]`. Dimensi
  unpacked ditulis SETELAH kurung lebar: `uint[8][4]` = 8-bit × 4 elemen.

**Catatan penting:** Base literal `'s` (signed) **ditolak** — signedness di `.mv`
ditegakkan lewat TIPE (`signed logic[N]`), bukan lewat base literal. Menangkap
lalu membuangnya akan menghilangkan signedness secara diam-diam.

**Catatan `shortreal`:** `shortreal` adalah floating point 32-bit (IEEE 1800 §6.4),
beda dari `real` (64-bit f64). Signedness tidak berlaku (floating point).
Lebar bit = 32. Digunakan untuk data real yang memakai memori lebih sedikit
dibanding `real`, mis. dalam array besar atau testbench. Konversi antar
`shortreal` dan bit-vector via `$shortrealtobits` / `$bitstoshortreal`
(IEEE 1800 §21.11).

## 4.2 Array (unpacked)

```mv
sig : logic[8][4]        // 4 elemen, tiap 8-bit → logic [7:0] sig [0:3]
mat : uint[8][8]         // matriks 8×8
rom : logic[8][4] = '{1, 2, 3, 4}   // array literal → '{1, 2, 3, 4}
```

`Type[N][M]` = array N×M (indeks 0..N-1, 0..M-1). Emisi: `[0:N-1][0:M-1]`.

Multi-dimensi (F39): `Type[N][M][K]` di-emit `[0:N-1][0:M-1][0:K-1]` dan
disimulasikan penuh di engine — init nested `'{'{1,2},'{3,4}}` di-flatten
row-major ke elemen flat; index statik/dinamis `mat[i][j]`, port array, dan
row select `mat[i]` (sub-array) bekerja.

## 4.3 Alias tipe

```mv
type Addr = logic[15:0]
type Data = logic[31:0]
type ByteArray = logic[8][256]
```

Emisi (di package bila di dalam `package`, atau di **scope file**):

```systemverilog
typedef logic [15:0] Addr;
typedef logic [31:0] Data;
typedef logic [7:0]  ByteArray [0:255];
```

**Catatan LRM 1800 §23.2.1.2 + §26.3.** Nama yang dipakai di ANSI
port list / parameter port list di-resolve di scope **enclosing**, bukan di body
module. Jadi typedef yang ditulis di dalam badan module pun di-emit di **scope
file**, tepat sebelum deklarasi module — kalau tetap di body,
`output Word8 v` tidak ter-resolve dan tool EDA menolaknya:

```
%Error: Cannot find file containing interface: 'Word8'
```

Hal yang sama berlaku untuk `use pkg::*` → `import pkg::*;`. Konsekuensi:
nama typedef level file bersifat **global** dalam desain, jadi dua file `.mv`
di direktori yang sama tidak boleh mendeklarasikan nama yang sama (ditolak
E2007). Pakai `package` bila butuh nama yang sama di dua unit berbeda.

## 4.4 Struct

```mv
packed struct Packet {
    valid : bit,
    addr  : Addr,
    data  : Data
}
```

Tanpa kata `packed` = unpacked. Emisi:

```systemverilog
typedef struct packed {
    bit  valid;
    Addr addr;
    Data data;
} Packet;
```

## 4.4a Union (packed)

```mv
packed union U32 {
    word  : logic[31:0]
    bytes : logic[7:0][4]
}
```

Union selalu packed (tidak ada unpacked union). Emisi:

```systemverilog
typedef union packed {
    logic [31:0] word;
    logic [7:0]  bytes [4];
} U32;
```

Akses field union sama dengan struct: `u.word`, `u.bytes[0]`.

## 4.5 Enum

```mv
enum State { IDLE, RUN, DONE }
enum(3) Color { RED = 0, GREEN = 2, BLUE = 4 }   // lebar eksplisit 3-bit
```

Emisi:

```systemverilog
typedef enum logic [1:0] { IDLE, RUN, DONE } State;
typedef enum logic [2:0] { RED = 3'd0, GREEN = 3'd2, BLUE = 3'd4 } Color;
```

Lebar implisit = `clog2(jumlah anggota)` (minimal 1). Nilai boleh eksplisit
(`= expr`), nilai berikutnya auto-increment.

## 4.6 Queue (dynamic array) — F40 / F40b

```mv
sig q : logic[7:0][$]
sig names : string[$]
```

`Type[$]` = **queue SV** (dynamic array, panjang berubah saat runtime).
Emisi (queue dirender **setelah nama**):

```systemverilog
logic [7:0] q[$];
string names[$];
```

Operasi memakai method-call SV apa adanya (di-check sebagai `MethodCall`,
argument dievaluasi):

```mv
q.push_back(8'd3)     // tambah di belakang
q.push_front(8'd1)     // tambah di depan
x = q.pop_front()      // ambil + buang depan
n = q.size()           // panjang
q.delete()             // kosongkan
v = q[0]               // indeks (0..size-1)
```

Aturan:
- `[$]` hanya sbg **dim terakhir** (`logic[7:0][$]`, bukan `[$][4]`).
- Lebar elemen = tipe dalamnya (`logic[7:0][$]` → 8-bit) — index `q[i]`
  menghasilkan elemen 8-bit.
- Queue kosong by-design: tak dianggap "uninitialized register" (WR0014
  dikecualikan); diisi via method, bukan assignment langsung.
- **Queue lewat typedef didukung penuh (F40b).** `type Q = logic[7:0][$]`
  (SV `typedef logic [7:0] Q [$];`) boleh dipakai sebagai tipe **var maupun
  port**: `sig q : Q` dan `out q : Q` keduanya dimodelkan sebagai queue
  (storage bit-vector dinamis di engine).
- **Assignment pattern queue (F40b).** `q = '{a, b, c}` (atau hasil
  cast-to-queue berisi >1 elemen) menaruh **elemen 0 di bit terendah**:
  urutan operand = urutan elemen (`'{a,b,c}` → `q[0]=a`, `q[2]=c`).
- **Cast ke queue** didukung penuh via **typedef** + **assignment pattern**
  portabel: `type Q = logic[7:0][$];` lalu `q = Q'(x)` di-emit sebagai assignment
  pattern **`'{ x }`** (bukan static cast `Q'(x)`). Alasan: `Q'(x)` (static
  cast ke tipe queue) **ditolak verilator** (`UNSUPPORTED`), dan `Q'{x}`
  (typed assignment pattern) **ditolak iverilog** — hanya `'{ x }` (untyped
  assignment pattern) valid di **kedua** tool EDA. Cast inline
  `logic[7:0][$]'(x)` bukan SV valid → tetap ditolak **E2005** (pakai
  typedef). Hasil: queue 1-elemen (`'{ x }` → 1 elemen = `x`).
  - **Caveat iverilog**: iverilog **tidak mendukung queue sebagai port
    module** — batasi queue ke variabel lokal di TB, atau gunakan verilator
    untuk modul ber-port queue. Ini keterbatasan iverilog, bukan bug generasi.
  - **Simulator mivon (`mivon sim`) mendukung queue penuh** — method
    (`push_back`/`push_front`/`pop_front`/`pop_back`/`insert`/`delete`/`size`/
    `exists`), indeks `q[i]`/`q[$]`, cast, assignment pattern, var & port
    queue.

## 4.6b Associative Array (IEEE 1800 §6.6.3) — F90

`Type[*]` = associative array dengan indeks integer; `Type[string]` = associative
array dengan indeks string. Emisi: `Type [*]` / `Type [string]` setelah nama
sinyal (mirip queue `[$]`, namun `*` / `string` adalah key type).

```mv
sig  cache   : logic[32:0][*]           // assoc array keyed by int
sig  names   : logic[7:0][string]       // assoc array keyed by string
```

Emisi:

```systemverilog
logic [32:0] cache [*];
logic [7:0]  names [string];
```

Aturan:
- `*` / `[string]` harus berada di **dim terakhir** (tidak boleh diikuti oleh
  unpacked dim `[N]` atau queue `[$]`). `logic[8][*][4]` dan
  `logic[8][*][$]` ditolak — SV tidak mengizinkan assoc array di tengah
  dimensi unpacked.
- Index `aa[i]` dengan `i` bertipe int untuk `[*]`, atau string untuk
  `[string]`.
- `type CC = logic[32:0][*]` didukung (typedef) →
  `typedef logic [32:0] CC [*];` di `.svh`.
- Assoc array boleh sebagai **port module** (`in`/`out`/`inout`) dan sebagai
  **field struct** / elemen array.
- Engine simulator mivon mendukung assoc array penuh (read/write via index).
- Tool EDA lain (iverilog/verilator) mendukung assoc array sebagai tipe SV
  standar.

## 4.7a Struct assignment pattern (F50)

Struct assignment pattern `'{field: value, ...}` untuk inisialisasi packed
struct dengan nama field:

```mv
pkt <= '{valid: 1, addr: ptr, data: din}
```

Di-emit ke SV sebagai `'{valid: 1, addr: ptr, data: din}` (valid di
verilator dan iverilog). Bisa dicampur dengan ekspresi sebagai nilai field.
Positional array literal `'{1, 2, 3, 4}` tetap didukung sebagai `ArrayLit`
terpisah.

## 4.7 Array manipulation methods + `with (item …)` (F41 / F84–F89)

Method array untuk queue/dynamic array didukung penuh (LRM 1800 §7.12):
locator `find`/`find_first`/`find_last`/`find_index`/`find_first_index`/
`find_last_index`, reduction `sum`/`product`/`and`/`or`/`xor`, ordering
`min`/`max`/`sort`/`rsort`/`reverse`/`shuffle`, dan `unique`/`unique_index`.

Klausa `with (expr)` boleh **tanpa kurung argumen** (`q.find with (item > 3)`,
bentuk LRM) maupun dengan (`q.find() with (...)`); iterator implisit
**`item`** di-bind per elemen. Untuk reduction/ordering nilai clause dipakai
sebagai kunci/nilai (`q.sum with (item * 2)`, `q.sort with (item)`);
`min`/`max` mengembalikan **elemen** yang kuncinya minimum/maksimum,
bukan nilai kunci. Locator memakai clause sebagai kondisi boolean.
`unique` **mengembalikan queue baru** (tidak mengubah sumber);
`unique_index` mengembalikan queue **indeks** kemunculan pertama tiap nilai
unik (tiap indeks 32-bit). Iterator `item` boleh diakses **field struct**-nya
bila elemen bertipe struct packed: `q.find with (item.x > 3)`,
`q.sum with (item.y)`.

Method bernama keyword (`unique`/`and`/`or`/`xor`) boleh dipanggil setelah `.`
(`q.unique()`, `q.and()`). Method boleh **bertaut pada hasil temporer**
(`q.unique().size()`, `q.find with (item > 1).unique().size()`,
`q.unique().sum()`).

**Caveat**: iverilog tak mendukung `with` clause (limit tool);
verilator & `mivon sim` OK.

**Index/range pada queue & hasil method = ELEMEN (F89).** `q[i]` dan
`q[a:b]` (rentang **ascending**) pada queue/dynamic array memilih **ELEMEN**
ke-`i` / sub-queue elemen `a..b` (LRM 1800 §7.12.1) — lebar hasil = lebar
elemen (`elem_width`), bukan satu bit. Hal yang sama berlaku pada hasil
method yang mengembalikan queue: `q.unique()[1]` = elemen ke-1 hasil
`unique` (bukan bit ke-1). Slice di-clamp ke size AKTUAL: batas atas di
luar → di-clamp ke size (`q[0:9]` pada 4-elemen → 4 elemen); indeks awal
di luar batas / rentang **descending** (`q[3:0]`) / queue kosong → queue
**kosong**.

## 4.8 Header Mivon HDL (`.mvh`) — F43

File `.mvh` = **header Mivon HDL** — padanan `.svh` untuk `.sv`. HANYA
berisi definisi bersama (typedef level file, package, interface). Konten
fungsional (module, program, class, function, task) **ditolak** di level
type-check dengan error **E2008** berposisi.

```mv
// defs.mvh
type Addr = logic[15:0]
package hdr_pkg {
    const MAX_CNT = 15
    enum State { IDLE, RUN, DONE }
}
interface bus_if {
    in clk : bit
}
```

Output: HANYA `defs.svh` (dengan include guard). `defs.sv` **tidak ditulis**.

Penggunaan dari `.mv` lain (konteks gabungan F9):
```mv
module counter {
    use hdr_pkg::*
    in clk : bit
    out addr : Addr
    ...
}
```

`mgen` batch otomatis mendeteksi `.mvh` via ekstensi — `types.mvh` +
`counter.mv` di-transpile bersama, package lintas-file lolos check.
`mivon run a.mvh b.mv` juga didukung (transpile on-the-fly).

## 4.9 Escape hatch `@sv` (F40)

Sisipan SystemVerilog **mentah (verbatim)** untuk konstruk SV yang belum
didukung bahasa `.mv`. Isi diambil LANGSUNG dari source (bukan token .mv)
oleh lexer — jadi karakter apa pun (`|->`, `##`, `` `macro ``, `"string"`,
`;`) lolos tanpa error. Type-check & codegen melewatinya (konservatif,
seperti `assert property`); isi di-emit apa adanya (di-indent seragam).

```mv
comb {
    @sv {
        // SV mentah — apa pun boleh, termasuk operator SVA & macro
        assert property (@(posedge clk) disable iff (rst_n == 0) inc |-> $past(count) + 1'b1 == count);
        `MY_MACRO(x, y);
        $monitor("t=%0t y=%0d", $time, y);
    }
}
```

Aturan:
- `@sv` wajib diikuti `{ ... }`; body dibatasi oleh brace **seimbang** yang
  paham string `"..."` DAN komentar (`//`, `/* */`) — `{`/`}` di dalamnya
  tidak dihitung.
- Emisi verbatim: tidak ditambah `;` — user menulis isi persis. Statement
  `.mv` **di luar** `@sv` tetap tanpa `;` (aturan .mv).
- `@sv` juga menonaktifkan W3003/W3004 (bacaan tak terlihat checker) dan
  dikecualikan dari E3004 (driver tersembunyi).
