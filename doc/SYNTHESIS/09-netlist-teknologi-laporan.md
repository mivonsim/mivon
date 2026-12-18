# 9. Model Netlist, Technology Library, & Report

## 9.1 Model Netlist (crate `mivon-netlist`)

Netlist hasil technology mapping (dari SIR, bukan dari AST):

```rust
pub struct Netlist {
    pub modules: Vec<NetlistModule>,
    pub cells: Vec<CellInstance>,
    pub nets: Vec<Net>,
}

pub struct CellInstance {
    pub id: CellInstanceId,
    pub cell_type: CellTypeId,
    pub connections: Vec<PinConnection>,
}

pub struct Net {
    pub id: NetId,
    pub driver: Option<PinRef>,   // 1 driver
    pub sinks: Vec<PinRef>,       // N loads
}
```

Contoh:

```text
U1 NAND2_X1   U2 INV_X2   U3 DFF_X1

NET0  A → U1.A   B → U1.B
NET1  U1.Y → U2.A
NET2  U2.Y → U3.D
```

Aturan: (1) **1 driver, N loads** — acyclic DAG; (2) lebar final; (3) traceability `src_map` → `file:line:col` RTL. Serialisasi `.mvnet` (teks deterministik, bisa di-diff/commit) + `netlist.v` (Verilog structural) + `netlist.json`.

## 9.2 Technology Library (crate `mivon-tech`)

Mivon tidak menganggap semua hardware punya gate yang sama:

```text
Technology
├── cells        (NAND2_X1, area=1.2, pins A/B/Y)
├── pins
├── timing       (A→Y rise/fall, setup/hold)
├── area
├── power
└── constraints
```

Sumber: **Liberty (`.lib`)** → parser subset → *Mivon Technology Database* (biner content-addressed, pola MICD):

```text
.target/technology/
├── cells.mdb
├── timing.mdb
├── area.mdb
└── power.mdb
```

Back-end bawaan: `generic`, `fpga` (fpga-x7: LUT6/FF/CARRY4/BRAM36/DSP48/IO/BUFG), `asic` (cell library dari `.lib`), `custom`. P&R ASIC → external tool (konservatif, ditolak `mimpl` dengan pesan jelas).

**Liberty parser (fase 6 — `mivon-tech/src/liberty.rs`):**

- Subset yang didukung: `library` (name, delay_model, time_unit), `cell` (area, footprint, pin), `pin` (direction, capacitance, function, timing), `timing` (related_pin, `rise/fall_propagation_delay (scalar)`) → `TimingArc`. Grup/atribut lain (`technology`, `voltage_unit`, `ff`, `timing_sense`, `leakage_power`, …) di-skip toleran tanpa error.
- Delay dikonversi ke ns sesuai `time_unit`; `LibertyCell::arc_delay_ns(from, to)` ambil maksimum rise/fall — dipakai STA ASIC di fase 7.
- **`.libmdb`**: format teks deterministik (dapat di-commit/di-diff, ala `.mvnet`) via `save_mdb`/`load_mdb` — pola MICD sederhana.
- Contoh: `examples/synth/generic.lib` (4 sel: NAND2_X1/NOR2_X1/INV_X1/DFF_X1 + area + timing arc).

## 9.3 Report

Output `mivon synth` (ke `build/synth/`):

| File | Isi |
|------|-----|
| `netlist.v` | Verilog structural |
| `netlist.json` | netlist JSON (GUI/CI) |
| `synthesis.rpt` | ringkasan sintesizability + utilisasi |
| `area.rpt` | estimasi area (gate count / LUT+FF) |
| `timing.rpt` | WNS/TNS + critical path |
| `hierarchy.rpt` | hierarki modul |

```text
Mivon Synthesis Report
=======================
Modules:           1,582
Registers:         84,231
Combinational:    391,822
Mapped cells:      NAND2 128,221 · NOR2 31,442 · INV 64,231 · MUX 22,981 · DFF 84,231
Area:              124,832.4
Critical path:     8.72 ns
Target:            10.00 ns
Slack:             +1.28 ns
```
