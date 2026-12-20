# 6. Optimisasi yang Wajib (S4–S11)

Minimal yang harus dimiliki Mivon:

| Optimasi | Contoh | Hasil |
|----------|--------|-------|
| **Constant propagation** | `a & 0` | `0` |
| **Identity** | `a & 1`, `a \| 0`, `a + 0`, `a * 1` | `a` |
| **Double inversion** | `~~a` | `a` |
| **Dead logic elimination** | node tanpa load (kecuali port/`(* keep *)`) | dihapus + fanout |
| **CSE** | `x = a&b; y = a&b` | `t = a&b; x=t; y=t` (1 node) |
| **MUX simplification** | `mux(1, a, b)`, `mux(c, a, a)` | `a` |
| **Arithmetic simplify** | `a * 2^k`, `a << k`, `x ? x : y` | `a << k`, `x \| y` |
| **Bit-width optimization** | `assign x[3:0] = a[7:0] + b[7:0];` | adder 8-bit → 4-bit, bits atas di-prune |

## 7. Width Optimization (Bit-Width Analysis)

Penting untuk hardware: `logic [2:0] x; assign x = a + b;` (a,b 32-bit) — tidak perlu adder 32-bit jika analisis range menunjukkan hanya 3 bit.

```rust
pub struct BitWidthInfo {
    pub known_bits: ...,
    pub unknown_bits: ...,
    pub minimum_width: usize,
    pub maximum_width: usize,
    pub signedness: bool,
}
```

SIR menyimpan lebar per node/register (`SirNode.width`, `SirRegister.width`). Optimizer mengecilkan datapath: operasi yang hanya memengaruhi bit `[required_width-1:0]` di-truncate, input upper-bit yang tidak memengaruhi output di-prune (bit-tracking dua arah). Hasilnya diukur di report area ("bits saved").

## 8. FSM Synthesis

RTL state machine (`IDLE → READ → WRITE → IDLE`) dikenali secara eksplisit:

```text
FSM
├── states        (IDLE, READ, WRITE)
├── transitions   (kondisi antar state)
├── inputs
└── outputs       (Moore/Mealy)
```

Encoding dapat dipilih: **binary** (`IDLE=00, READ=01, WRITE=10`), **one-hot** (`001, 010, 100`), **gray**, atau **custom**. Detection: signal yang di-assign `case` dengan label konstanta & hanya di proses sequential (sekarang: `fsm_hint` di S1; ekstraksi penuh menyusul).
