# 7. Clock, Reset & CDC

Clock/reset BUKAN signal biasa:

```rust
pub struct ClockDomain {
    pub clock: ValueId,
    pub frequency: Option<f64>,
    pub phase: f64,
    pub reset: Option<ValueId>,
    pub registers: Vec<RegisterId>,
    pub crossings: Vec<(RegisterId, RegisterId)>,
}
```

- Per `SirRegister.clock` → group ke `ClockDomain`.
- **CDC analysis** mendeteksi crossing antar domain (`clk_100 → clk_50`) dan memberi warning bila tidak ada sinkronisasi (`--cdc-report` sudah ada di simulator; synthesis menyediakan grafik domain dari SIR).
