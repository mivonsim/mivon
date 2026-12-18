# 4. Pass Manager & Preset

## 4.1 Trait pass

```rust
pub trait SynthPass {
    fn name(&self) -> &'static str;
    /// Jalankan pass; kembalikan jumlah rewrite (fold/alias/simplify/eliminasi).
    fn run(&mut self, ctx: &mut SynthContext) -> Result<usize, SimError>;
}

pub struct SynthPipeline {
    passes: Vec<Box<dyn SynthPass>>,
}
impl SynthPipeline {
    pub fn add<P: SynthPass + 'static>(&mut self, pass: P) -> &mut Self;
    /// Ownership move (tanpa clone) → (module, Vec<PassResult>).
    pub fn run(&mut self, module: SirModule) -> Result<(SirModule, Vec<PassResult>), SimError>;
    pub fn with_preset(name: &str) -> Result<Self, SimError>;
}
```

`PassResult { name, nodes_before, nodes_after, changed }` dihitung pipeline per pass (untuk report/statistik). Pipeline `with_preset` mengakhiri dengan **fixed-point**: `ConstFold + DCE` sekali lagi agar optimasi yang membuka peluang fold baru (mis. `Mux(Not(c),t,f)` → swap → sel konstanta) ikut ter-simplify.

Contoh komposisi:

```rust
pipeline.add(ConstantPropagation);
pipeline.add(DeadLogicElimination);
pipeline.add(BooleanSimplify);
pipeline.add(MuxOptimize);
pipeline.add(ArithmeticOptimize);
pipeline.add(RegisterOptimize);
pipeline.add(TechMap);
```

## 4.2 Preset

| Preset | Output mapping | Tujuan |
|--------|----------------|--------|
| `generic` | `AND OR XOR MUX ADD REGISTER...` | debugging compiler / DAG bersih |
| `fpga` | `LUT6 FF BRAM DSP48 IO` (Xilinx 7-series style) | `mivon synth --preset fpga` |
| `asic` | cell library (`NAND2 NOR2 INV AOI OAI MUX DFF BUF`) | `mivon synth --preset asic --lib sky130.lib` |
| `custom` | library hardware sendiri (AETHERX dll) | `--lib` + `--tech-custom` |

Pemilihan preset di CLI: `mivon synth --preset fpga` (default) / `--preset generic` / `--preset asic --lib my.lib`.
