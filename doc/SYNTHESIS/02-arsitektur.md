# 2. Arsitektur Menyeluruh

```
        .mv source                      .sv/.svh
              │                              │
              └────────────┬─────────────────┘
                           ▼
                  ┌─────────────────┐
                  │  Preprocessor   │        (reuse — MICD)
                  └────────┬────────┘
                           ▼
                  ┌─────────────────┐
                  │  Lexer / Parser │        (reuse)
                  └────────┬────────┘
                           ▼
                  ┌─────────────────┐
                  │   RTL IR        │        AST + HIR
                  └────────┬────────┘
                           ▼
                  ┌─────────────────┐
                  │  Elaboration    │        params/generate/hierarchy/types
                  │  → IrDesign     │        (reuse — sudah ada)
                  └────────┬────────┘
                           ▼
           ═══════ mivon-sir (crate baru) ═══════
                  ┌─────────────────┐
                  │  RTL → SIR      │        lowering (lower.rs)
                  │  SirModule      │        node-based, register eksplisit
                  └────────┬────────┘
                           ▼
           ═══════ mivon-synth (pass manager) ═══════
                  ┌─────────────────────────┐
                  │  Synthesis Optimizer    │  const prop · DCE · CSE
                  │  (pass manager)         │  boolean · mux · arith
                  │                         │  width · FSM · register
                  └───────────┬─────────────┘
                              ▼
                  ┌───────────────────────┐
                  │  Technology Mapping   │  mivon-tech (generic/fpga/asic)
                  └───────────┬───────────┘
                              ▼
                  ┌───────────────────────┐
                  │  Technology Netlist   │  mivon-netlist (mapped cells)
                  └───────┬───────────────┘
                          ▼
               ┌──────────┼──────────┐
               ▼          ▼          ▼
           Verilog    JSON / IR   Reports
           Netlist    Netlist     Area / Timing
               │
               ▼
         mivon mimpl → mivon msta (P&R + STA)
```

**Aturan emas:** `AST → Verilog` DILARANG. Semua tahap synthesis berjalan di atas SIR/netlist, bukan di atas statement AST. Ini yang memungkinkan optimasi serius (const folding, CSE, width reduction, retiming) tanpa melawan struktur syntax.
