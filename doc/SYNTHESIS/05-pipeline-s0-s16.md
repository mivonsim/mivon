# 5. Pipeline Synthesis (S0–S16)

```text
S0  Parse                    (reuse)          S9  FSM optimization
S1  Elaborate → IrDesign     (reuse)          S10 Register optimization
S2  RTL normalization                          S11 Structural optimization
S3  Lower RTL → SIR          (mivon-sir)      S12 Technology mapping
S4  Constant propagation                      S13 Netlist optimization
S5  Dead logic elimination                    S14 Timing analysis (STA)
S6  Boolean optimization                      S15 Area estimation
S7  Arithmetic optimization                   S16 Emit netlist
S8  Mux optimization
```

Setiap pass stateless-deterministik: `SIR → SIR` (S4–S11), `SIR → Netlist` (S12–S13), `Netlist → laporan` (S14–S16). Hasil tiap pass dapat di-dump untuk debug: `mivon synth --dump-sir` (sebelum opt), `--dump-sir-opt` (setelah opt), `--dump-netlist`.
