# 6. Module — Mivon HDL

## 6.1 Kerangka umum

```mv
module name #(params) {
    // ── ports ──
    in  ...
    out ...

    // ── internals ──
    sig / reg / const

    // ── logika ──
    seq / comb / always / latch / initial / final

    // ── struktur ──
    inst / for / if
}
```

## 6.2 Parameter (generics)

```mv
module fifo #(
    WIDTH : int  = 8,          // param bertipe
    DEPTH : int  = 16,
    T     : type = logic[8]    // parameter tipe
) {
    ...
}
```

Emisi:

```systemverilog
module fifo #(
    parameter int      WIDTH = 8,
    parameter int      DEPTH = 16,
    parameter type     T     = logic [7:0]
) (...);
```

`type` parameter memungkinkan modul generik terhadap tipe sinyal.

## 6.3 Port

```mv
module counter {
    in  clk, rst_n : bit
    in  enable     : bit
    out count      : logic[7:0]
    out packet     : Packet
    inout data     : logic[7:0]
}
```

Emisi (ANSI port list):

```systemverilog
module counter (
    input  bit               clk,
    input  bit               rst_n,
    input  bit               enable,
    output logic [7:0]       count,
    output counter_pkg::Packet packet,
    inout  logic [7:0]       data
);
```

Aturan:
- Satu baris = satu arah; boleh banyak nama dipisah koma.
- Port `out` yang di-drive blok `seq`/`comb` **langsung** — tidak perlu internal
  reg + `assign` (valid SV: `output logic` boleh di-assign dari always block).
- Opsional: `out count : logic[7:0] = '0` → inisialisasi/reset value.
- Jika `reg`/`sig` dengan nama yang sama dan nilai awal ada
  (`reg count : logic[7:0] = '0` + `out count : logic[7:0]`), deklarasi
  ganda di SV tidak sah — codegen men-skip `reg`-nya dan memindahkan nilai
  awal ke deklarasi port (`output logic [7:0] count = 8'h0;`, sah LRM 1800
  §6.8.2). Input port tidak boleh diinisialisasi → nilainya diabaikan.

## 6.4 Signal, Register, Wire, Konstanta

```mv
// signal biasa (wire/var)
sig        : logic[7:0]
addr, data : logic[15:0]

// register (dengan reset value opsional)
reg count  : logic[7:0] = '0

// net Verilog (F75, LRM 1800 §6.5/§10.2) — untuk `assign` kontinu
wire w     : bit
wire bv    : logic[7:0]

// varian net resolution (F76, LRM 1800 §6.5) — `triand`/`trior` = alias
// `wand`/`wor`; contoh: `examples/mv/nets.mv`
wand wa    : bit
wor wo     : logic[7:0]
tri tr     : bit

// konstanta → localparam
const DEPTH_LOG = 4
const MASK      : logic[7:0] = 8'hF0
```

Emisi:

```systemverilog
logic [7:0] sig;
logic [15:0] addr, data;
logic [7:0] count;             // reset value dipakai di always_ff
wire w;
wire [7:0] bv;                 // `wire` = net sendiri, tanpa `bit`/`logic`
wand wa;
wor [7:0] wo;                  // AND/OR-resolution multi-driver (F76)
tri tr;
localparam DEPTH_LOG = 4;
localparam logic [7:0] MASK = 8'hF0;
```

Aturan `wire`: hanya `bit`/`logic` (signed) / typedef / array-nya (E2005
menolak `int`/`real`/`string`/`queue`). Init inline sah
(`wire w : bit = a & b` → `wire w = a & b;`, LRM §10.2).
 Berlaku sama untuk semua varian net F76 (`wand`/`wor`/`tri`/`tri0`/`tri1`/
`supply0`/`supply1`). Catatan tool: iverilog bersih; verilator `--lint-only`
menolak `wand`/`wor` (`UNSUPPORTED` — limit tool, bukan output salah;
`tri`/`wire` lolos).

## 6.5 Blok logika: `seq`, `comb`, `always`, `latch`

### `seq` — sequential (pengganti `always_ff`)

```mv
seq(clk, rst_n) {
    if (!rst_n) {
        count <= '0
    } else if (enable) {
        count <= (count == 99) ? '0 : count + 1
    }
}
```

Aturan reset:
- `seq(clk)` — tanpa reset.
- `seq(clk, rst_n)` — **async reset**; aktif-low otomatis bila nama berakhiran
  `_n`, aktif-high jika tidak.
- `seq(clk, rst_n, sync)` — reset **synchronous** (tanpa `or negedge`).
- `seq(negedge clk, ...)` — edge negatif.

Emisi:

```systemverilog
always_ff @(posedge clk or negedge rst_n) begin
    if (!rst_n) begin
        count <= '0;
    end else if (enable) begin
        count <= (count == 99) ? '0 : count + 1;
    end
end
```

- Assignment **hanya** non-blocking `<=` di dalam `seq` (dipaksa type-check).
- Reset value register (`reg x : T = init`) otomatis menjadi isi cabang reset.

### `comb` — combinational (pengganti `always_comb`)

```mv
comb {
    packet.valid = enable
    packet.addr  = count
    packet.data  = '0
}
```

Emisi:

```systemverilog
always_comb begin
    packet.valid = enable;
    packet.addr  = count;
    packet.data  = '0;
end
```

- Assignment **hanya** blocking `=` di dalam `comb` (dipaksa type-check).
- Sensitivity list di-infer otomatis (sama seperti `always_comb`).

### `always` / `latch`

```mv
always {
    @(posedge clk)
    x = y + 1
}
latch {
    if (en) q = d
}
```

Emisi: `always begin ... end` / `always_latch begin ... end`.

#### `always @(event)` — event di header (IEEE 1800 §9.2)

Bentuk SV-kompatibel dengan event control di header blok `always`:

```mv
always @(posedge clk) {
    x = y + 1
}

always @(negedge clk) {
    x = y - 1
}

always @(*) {
    y = a & b
}

always @(posedge clk or negedge rst_n) {
    if (!rst_n) {
        x = '0
    } else {
        x = y + 1
    }
}
```

Emisi:

```systemverilog
always @(posedge clk) begin
    x = y + 1;
end

always @(*) begin
    y = a & b;
end
```

Aturan:
- `event` opsional: bila tidak ditulis, bentuk `always { ... }` (event di dalam body).
- Event yang didukung: `posedge <sig>`, `negedge <sig>`, `<sig>`, `*`, dan kombinasi dengan `or`.
- `always @(posedge clk)` dengan blocking `=` = logika kombinasional terkelok clock (sequential).
- Untuk logika sekuensial dengan non-blocking `<=`, pakai `seq(clk, ...)` alih-alih `always @(posedge clk)`.

## 6.6 Statement dalam blok

| `.mv` | Emisi SV |
|-------|----------|
| `if (c) { ... } else { ... }` | `if (c) begin ... end else begin ... end` |
| `case (e) { 0: { ... } 1, 2: { ... } default: { ... } }` | `case (e) 0: begin ... end 1, 2: ... default: ... endcase` |
| `for i in 0..N { ... }` (behavioral) | `for (int i = 0; i < N; i = i + 1) begin ... end` |
| `for i in 0..N step 2 { ... }` (F41) | `for (int i = 0; i < N; i = i + 2) begin ... end` |
| `while (c) { ... }` | `while (c) begin ... end` |
| `do { ... } while (c)` (F38) | `do begin ... end while (c);` |
| `emit ev` / `-> ev` (F38) | `-> ev;` — event trigger |
| `repeat (n) { ... }` | `repeat (n) begin ... end` |
| `repeat (n) @(posedge clk) {}` (F44) | `repeat (n) @(posedge clk) ;` |
| `forever { ... }` | `forever begin ... end` |
| `await (c) { ... }` / `wait (c) { ... }` | `wait (c) begin ... end` |
| `await all` / `wait fork` (F45) | `wait fork;` |
| `stop fork` / `disable fork` (F45) | `disable fork;` |
| `stop <label>` / `disable <label>` (F45) | `disable label;` |
| `fork { ... } { ... } join / join_any / join_none` | `fork begin ... end begin ... end join[_any\|_none]` |
| Tiap branch fork boleh pakai `<=` (non-blocking) karena branch di-validasi sebagai konteks seq — cocok untuk modeling hardware concurrent. Blok `=` (blocking) juga diizinkan bila fork berada di dalam `initial`/`final`. |
| `override x = v` / `force x = v` (F46) | `force x = v;` |
| `restore x` / `release x` (F46) | `release x;` |
| `assume (c) A else B` (F66) | `assume (c) A; else B;` |
| `cover (c) [A]` (F69) | `cover (c) A;` — tanpa `else` |
| `case (e) inside { ... }` (F70) | `case (e) inside ... [lo:hi] ...` |
| `unique`/`priority`/`unique0 if (c) { ... }` (F71) | `unique if (c) begin ...` |
| `foreach (arr[i]) { ... }` | `foreach (arr[i]) begin ... end` |
| `@(posedge clk) stmt` | `@(posedge clk) stmt` |
| `#10 stmt` | `#10 stmt` |
| `sig = expr` | `sig = expr;` (blocking) |
| `sig <= expr` | `sig <= expr;` (non-blocking) |
| `assign y = expr` (F75, module item) | `assign y = expr;` — continuous assignment |
| `sig += expr` (F36) | `sig += expr;` — compound `+= -= *= /= %= <<= >>= &= |= ^=` |
| `sig <<<= expr` (F36) | `sig <<<= expr;` — streaming left-shift assign (IEEE 1800 §11.10) |
| `sig >>>= expr` (F36) | `sig >>>= expr;` — streaming right-shift assign (IEEE 1800 §11.10) |
| `{a, b} >> n` (F36) | `{a, b} >> n;` — streaming concatenation unpack (IEEE 1800 §11.10): n bits dari kanan stream {a, b} di-unpack ke {a, b} dari kanan |
| `n << {a, b}` (F36) | `n << {a, b};` — streaming concatenation pack (IEEE 1800 §11.10): n bits dari stream di-pack ke {a, b} dari kiri |
| `sig++` / `sig--` (F36) | `sig++;` / `sig--;` — postfix |
| `++sig` / `--sig` (F37) | `++sig;` / `--sig;` — prefix |
| `j = ++sig` (F37) | `j = ++sig;` — prefix di RHS: nilai `sig+1` |
| `return expr` | `return expr;` |
| `break` / `continue` | `break;` / `continue;` |

Operand/operator: sama semantiknya dengan SV (`+ - * / % ** << >> & | ^ ~ ~^
^~ ! && || == != === !== < <= > >= ? :`, concat `{a,b}`, replication
`{n{a}}`, literal `'0 '1 'x 'z`, `8'hFF`, `32'd10`, `1.5`, `0xFF`, `0o17`,
`0b1011`, `1e3`, `1_000_000`).

### Select Operator (LRM 1800 §11.8.2)

Bentuk `q[hi:lo]` adalah **range select**; bentuk dengan lebar relatif
adalah **indexed part-select** dan memakai operator `+:` / `-:`:

```mv
q[7:0]        // range select        → q[7:0]
q[3 +: 8]     // part-select naik    → q[3 +: 8]   (bit 3..10)
q[11 -: 8]    // part-select turun   → q[11 -: 8]  (bit 4..11)
```

`width` pada `+:`/`-:` adalah **LEBAR** bit, bukan indeks akhir.

### Literal (LRM 1800 §5.7)

| Bentuk | Makna | Catatan |
|--------|-------|---------|
| `123` / `1_000_000` | desimal | `_` sebagai pemisah groups, diabaikan |
| `8'hFF` / `'hFF` | sized / unsized | basis `b`/`o`/`d`/`h` |
| `0xFF` / `0o17` / `0b1011` | basis tanpa lebar | setara `'hFF` / `'o17` / `'b1011` |
| `1.5`, `1e3`, `2.5e-2` | real | eksponen tanpa titik desimal sah |
| `'0` `'1` `'x` `'z` | fill | |
| `"teks"` | string | |

### Kata kerja DSL (bukan sintaks SystemVerilog)

`.mv` sengaja tidak meniru sintaks SV mentah. Lima kata kerja berikut punya
padanan DSL; bentuk SV tetap diterima sebagai alias, jadi kode lama tidak
rusak. Keduanya menghasilkan AST yang sama persis.

| `.mv` (DSL) | alias SV | emisi |
|------|------|----------|
| `emit ev` | `-> ev` | `-> ev;` |
| `override x = v` | `force x = v` | `force x = v;` |
| `restore x` | `release x` | `release x;` |
| `await all` | `wait fork` | `wait fork;` |
| `await (c) { }` | `wait (c) { }` | `wait (c) begin ... end` |
| `stop fork` | `disable fork` | `disable fork;` |
| `stop <label>` | `disable <label>` | `disable <label>;` |

Kata `emit`, `override`, `restore`, `await`, `stop` menjadi **reserved** di
`.mv`.

## 6.7 Instansiasi

```mv
// named — .port(signal); .port saja = auto-connect ke sinyal bernama sama
inst counter_small u_small (.clk, .rst_n, .enable, .count(count[3:0]))

// positional
inst alu u_alu (a, b, op, y)

// arrayed
inst flipflop u_ff[8] (.clk, .d(d_in), .q(q_out))
```

Emisi:

```systemverilog
counter_small u_small (
    .clk   (clk),
    .rst_n (rst_n),
    .enable(enable),
    .count (count[3:0])
);
alu u_alu (a, b, op, y);
flipflop u_ff[8] (
    .clk (clk),
    .d   (d_in),
    .q   (q_out)
);
```

Parameter instance — boleh ditulis **sebelum** maupun **setelah** nama
instance di `.mv`, tetapi **selalu di-emit sebelum** nama instance di SV,
karena bentuk `mod inst #(...)` ditolak iverilog maupun verilator:

```systemverilog
fifo #(.DEPTH(32)) u_fifo ( ... );
```

Menulisnya dua kali pada satu instansiasi ditolak error posisi.

### 6.7 `defparam` — Parameter Override (IEEE 1800 §13.4)

`defparam` mengubah nilai parameter modul dari luar instansi, tanpa
mengubah deklarasi modul aslinya:

```mv
module counter #(WIDTH = 8) {
    in  clk, rst_n : bit
    out count      : logic[WIDTH-1:0]
    reg count      : logic[WIDTH-1:0] = '0

    seq(clk, rst_n) {
        if (!rst_n) { count <= '0 }
        else { count <= count + 1 }
    }
}

module demo {
    in  clk, rst_n : bit
    out c8, c16    : logic[15:0]

    inst counter u8 (.clk, .rst_n, .count(c8))
    inst counter u16 (.clk, .rst_n, .count(c16))
    defparam u16.WIDTH = 16
}
```

Emisi SV:

```systemverilog
module counter #(parameter WIDTH = 8) (...);
    // ...
endmodule

module demo (...);
    counter u8 (...);
    counter u16 (...);
    defparam u16.WIDTH = 16;
endmodule
```

Aturan:
- `defparam path = value;` — `path` adalah referensi hierarkis ke parameter
  (mis. `u16.WIDTH`, `top.sub.WIDTH`), `value` adalah ekspresi konstanta.
- `defparam` hanya boleh merujuk ke parameter yang sudah dideklarasikan
  pada modul target. Path tak dikenal akan diterima di transpiler tapi
  dapat ditolak oleh tool EDA saat simulasi.
- `defparam` tidak boleh ditargetkan ke port atau sinyal — hanya parameter.

### 6.7.1 Bind (F78)

```mv
bind u_dut flag_monitor u_mon (.clk(clk), .flag(flag))
bind top.u_dut flag_monitor u_mon2 (.clk, .flag)
```

Emisi 1:1 (`bind u_dut flag_monitor u_mon (...);`), termasuk parameter
override dan bentuk arrayed. Module/param/port koneksi divalidasi sama
seperti `inst` bila module target dikenali (E2001/E2007); target hierarkis
sengaja tak divalidasi (urutan deklarasi tak tentu).

Catatan engine: `bind` body-module adalah verification-only passthrough —
sama seperti input SV-nya, instance bind dimaterialisasi tool EDA
(verilator bersih), bukan simulator mivon. Nama testbench hindari substring
`_bind` (heuristik auto-top menganggapnya modul assertion-bind, penalti
−500): contoh memakai `tb_mon`. `checker`/`endchecker` (LRM §17) reserved di
`.mv` — tak bisa jadi identifier, karena emisinya ditolak parser SV.

## 6.8 Generate (`for` / `if` di level module)

`for`/`if` di **badan module** (di luar blok logika) adalah generate:

```mv
module shiftreg #(N : int = 8) {
    in  clk : bit
    in  d   : bit
    out q   : logic[N-1:0]

    seq(clk) {
        q[0] <= d
    }
    for i in 1..N {
        seq(clk) {
            q[i] <= q[i-1]
        }
    }
}
```

Emisi (label `gen_<loopvar>` otomatis):

```systemverilog
always_ff @(posedge clk) begin
    q[0] <= d;
end
generate
    for (genvar i = 1; i < N; i = i + 1) begin : gen_i
        always_ff @(posedge clk) begin
            q[i] <= q[i-1];
        end
    end
endgenerate
```

**Label generate selalu unik per module (LRM 1800 §27.6).** Dua blok generate
dengan label sama di module yang sama adalah *duplicate declaration*. Karena
itu label yang sudah terpakai diberi sufiks `_1`, `_2`, … secara deterministik:

```mv
for i in 0..N { comb { q[i] = 1'b0 } }   // → begin : gen_i
for i in 0..N { comb { q[i] = 1'b1 } }   // → begin : gen_i_1
for j in 0..N { comb { q[j] = 1'b0 } }   // → begin : gen_j
if (N > 2) { comb { q[0] = 1'b0 } } else { comb { q[0] = 1'b1 } }
// → begin : gen_cond  /  begin : gen_cond_else
```

### 6.8.1 Generate case (F79)

`case` di **badan module** memilih blok generate via parameter/konstanta
(LRM 1800 §27.5) — mendukung multi-label (`,`) dan `default`, plus
`casez`/`casex`:

```mv
module gc_demo #(SEL = 1) {
    in clk : bit
    out y : logic[7:0]
    case (SEL) {
        0: {
            comb { y = 8'd10 }
        }
        1, 2: {
            comb { y = 8'd20 }
        }
        default: {
            comb { y = 8'd99 }
        }
    }
}
```

Emisi (label cabang `gen_case`, `gen_case_1`, … / `gen_case_else` unik
deterministik):

```systemverilog
generate
    case (SEL)
    0: begin : gen_case
        always_comb begin
            y = 8'd10;
        end
    end
    1, 2: begin : gen_case_1
        always_comb begin
            y = 8'd20;
        end
    end
    default: begin : gen_case_else
        always_comb begin
            y = 8'd99;
        end
    end
    endcase
endgenerate
```

## 6.9 Function & Task

```mv
func clog2(x : int) -> int {          // function → otomatis jadi fungsi SV
    var r : int = 0
    var n : int = x - 1
    while (n > 0) {
        r = r + 1
        n = n >> 1
    }
    return r
}

task send(data : logic[7:0], out ok : bit) {
    #10
    ok = 1
}
```

Emisi: `function int clog2(int x); ... endfunction` dan
`task send(...); ... endtask`.
`var` di dalam function = variabel lokal (`automatic`).

Catatan F34: initializer variabel lokal (`var n : int = x - 1`) DAN
`return expr` bekerja penuh end-to-end. Gaya port non-ANSI
(`input int x;` di baris terpisah) juga didukung penuh.

Catatan F35: function **REKURSIF** didukung penuh — function yang memanggil
dirinya sendiri TIDAK di-inline melainkan dieksekusi runtime via helper
`execute_module_function_call` (kedalaman maks 256). Gaya ANSI (`return n`)
dan non-ANSI (`fact = expr`) sama-sama bekerja; `return` kini menghentikan
seluruh blok (bukan hanya blok if) via flag `ast_return_pending`.

## 6.10 Interface

```mv
interface axi_lite {
    in  clk : bit
    sig awaddr : logic[31:0]
    sig awvalid : bit
    sig awready : bit
    // ...

    modport slave {
        in  awaddr, awvalid
        out awready
    }
}
```

Emisi: `interface axi_lite; logic [31:0] awaddr; ... modport slave (...);
endinterface`. Interface di-emit ke `.svh`.

#### Interface Parameter (mirip module parameter)

Interface boleh memiliki parameter, sama seperti module:

```mv
interface bus_if #(WIDTH = 8) {
    in  clk : bit
    sig data : logic[WIDTH-1:0]
    sig valid : bit

    modport master {
        in  clk
        out data, valid
    }
}
```

Emisi:

```systemverilog
interface #(
    parameter int WIDTH = 8
) bus_if;
    logic clk;
    logic [7:0] data;
    logic valid;
    modport master (
        input clk,
        output data,
        output valid
    );
endinterface
```

Parameter bisa berupa tipe (`type T = logic[8]`) atau nilai (`WIDTH : int = 8`).
Parameter interface dapat digunakan dalam tipe sig dan port di dalam body
interface (mis. `logic[WIDTH-1:0]`).

## 6.11 Virtual Interface (IEEE 1800 §25.5)

Virtual interface adalah referensi ke interface instance yang sudah ada.
Digunakan untuk menghubungkan variabel virtual ke instance interface konkret
dalam testbench:

```mv
interface axi_lite {
    in  clk : bit
    in  rst_n : bit
    sig awaddr : logic[31:0]
    sig awvalid : bit
    sig awready : bit
    modport master {
        in  clk, rst_n
        out awaddr, awvalid
        in  awready
    }
}

module dut {
    in  clk, rst_n : bit
    in  awaddr : logic[31:0]
    in  awvalid : bit
    out awready : bit

    reg awready : bit

    seq(clk, rst_n) {
        if (!rst_n) {
            awready <= 0
        } else {
            awready <= awvalid
        }
    }
}

module tb {
    sig clk, rst_n : bit
    sig awaddr : logic[31:0]
    sig awvalid : bit
    sig awready : bit

    virtual interface vif : axi_lite [master]

    inst dut u_dut (
        .clk(clk),
        .rst_n(rst_n),
        .awaddr(awaddr),
        .awvalid(awvalid),
        .awready(awready)
    )

    initial {
        clk = 0
        rst_n = 0
        #20
        rst_n = 1
        #10
        awaddr = 16'h1234
        awvalid = 1
        #10
        $display("VIRTUAL_IF_OK awaddr=%0h awvalid=%d awready=%d",
            awaddr, awvalid, awready)
        $finish
    }

    initial {
        clk = 0
        forever #5 clk = ~clk
    }
}
```

Emisi SV:

```systemverilog
interface axi_lite (...);
    ...
endinterface

module dut (...);
    ...
endmodule

module tb;
    ...
    virtual interface vif : axi_lite [master];

    dut u_dut (...);
    ...
endmodule
```

Aturan:
- `virtual interface nama : tipe_interface [modport];` — `tipe_interface`
  adalah nama interface yang sudah dideklarasikan, `modport` opsional
  untuk memilih subset port.
- `virtual interface` hanya boleh diinisialisasi lewat assignment
  (`vif = nama_interface_instance`) sebelum digunakan.
- Tidak bisa diinstansiasi ulang — hanya satu rujukan ke interface instance.

## 6.11 Clocking Block (SV LRM §14)

Clocking block digunakan untuk sinkronisasi testbench terhadap clock. Input
di-sample, output di-drive pada edge clock yang ditentukan.

```mv
clocking cb_driver @(posedge clk) {
    in  sig_a;
    out sig_b;
    inout sig_c;
}
```

Di-emit ke SV:
```systemverilog
clocking cb_driver @(posedge clk);
    input sig_a;
    output sig_b;
    inout sig_c;
endclocking
```

Clocking block bisa ditempatkan di level file (di luar module) atau di dalam
bad module sebagai `MItem::ClockingBlock`. Saat ini hanya didukung transpile
ke `.sv`; dukungan simulator bawaan untuk clocking block masih dalam pengembangan.
