# 3. SIR — Synthesis Intermediate Representation

## 3.1 Mengapa SIR?

RTL `assign y = (a & b) | c;` TIDAK dipertahankan sebagai bentuk AST. Diturunkan menjadi graf node:

```text
Node 0: AND   input0 = a   input1 = b
Node 1: OR    input0 = Node0  input1 = c
output y = Node1
```

```text
        a ───┐
             AND ───┐
        b ───┘      │
                    OR ─── y
        c ──────────┘
```

Synthesis tidak peduli struktur syntax; ia peduli *siapa menghitung apa*.

## 3.2 Data model (implementasi: `crates/mivon-sir/src/sir.rs`)

```rust
pub struct SirModule {
    pub name: Symbol,
    pub inputs: Vec<SirPort>,
    pub outputs: Vec<SirPort>,
    pub values: Vec<SirValue>,       // tabel nilai (SSA-like)
    pub wires: Vec<SirWire>,         // net bernama (koneksi RTL)
    pub nodes: Vec<SirNode>,         // graf logika kombinasi
    pub registers: Vec<SirRegister>, // FF eksplisit
    pub src_map: HashMap<Symbol, (String, usize, usize)>, // traceability
}

pub enum SirNodeKind {
    And, Or, Xor, Not,
    Mux,
    Add, Sub, Mul, Div, Mod,
    Shl, Shr, Sar,
    Eq, Ne, Lt, Le, Gt, Ge,
    ReduceAnd, ReduceOr, ReduceXor,
    Concat, Slice { msb: usize, lsb: usize },
    Buffer, TriState,
}

pub struct SirRegister {
    pub name: Symbol,
    pub d: ValueId,          // D-logic (hasil mux/add/...)
    pub q: ValueId,          // selalu SirValue::Reg(id)
    pub clock: ValueId,
    pub reset: Option<ResetSpec>,   // { signal, value, polarity, async }
    pub enable: Option<ValueId>,    // clock enable (iff signal tunggal)
    pub width: usize,
}

pub enum SirValue { Port(PortId), Wire(WireId), Const(LogicVec), Node(NodeId), Reg(RegisterId) }
```

## 3.3 Jangan dekat dengan Verilog

```systemverilog
always_ff @(posedge clk) begin
    if (rst)      q <= 0;
    else if (en)  q <= d;
end
```

menjadi SIR:

```text
REGISTER
├── clock = clk
├── reset = rst      (nilai 0, async)
├── enable = en
└── D = <graf node: mux(cond, ...)>
```

Bukan `always_ff → if → else → assignment`. SIR menyimpan **semantik register**, bukan syntax-nya.

## 3.4 Lowering RTL → SIR (implementasi: `lower.rs`)

Dari `IrDesign` (sudah type-checked + flatten):

- Port & signal → `SirPort`/`SirWire` + slot nilai.
- `Process::Sequential` → `SirRegister`: clock dari `ClockEdge`, reset dari `ResetInfo` (nilai/polaritas/async), enable dari `iff` (signal tunggal).
  **D-logic** dibangun dengan *mux builder*: statement `if/case` menjadi rantai `MUX` (branch tanpa assign = **hold/RegQ** untuk FF, 0 untuk comb).
- `Process::Combinational`/`CombReactive` → DAG node.
- Ekspresi → node (`BinaryOp` → node, `Cond` → `MUX`, select → `SLICE`).
  Lebar konstanta dinormalisasi ke lebar operand (`count + 1` → ADD 8-bit, bukan 32-bit literal SV); assignment mematuhi *context rule* (truncate / zero-extend ke lebar signal).
- Konstruk tak didukung dicatat di `LowerResult.skipped` (jujur, bukan diam-diam salah).

Contoh nyata `counter.sv` 8-bit (output `mivon synth --dump-sir`):

```text
── SIR module: counter ──
  ports  in=3 out=1     nodes 7     regs 1

Registers:
  r0  count  [7:0]  d=n6  q=q(count)  clk=clk  rst=rst_n(0x0,low,async)  ce=-

Nodes:
  n0  NOT      [0:0] <- rst_n
  n2  EQ       [0:0] <- q(count), 8'h63
  n3  ADD      [7:0] <- q(count), 8'h1
  n4  MUX      [7:0] <- n2, 8'h0, n3
  n5  MUX      [7:0] <- enable, n4, q(count)     # hold bila !enable
  n6  MUX      [7:0] <- n0, n1, n5               # reset branch
```
