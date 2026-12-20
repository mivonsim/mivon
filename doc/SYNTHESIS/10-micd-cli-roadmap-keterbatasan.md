# 10. MICD, CLI, Roadmap, & Keterbatasan

## 10.1 MICD Extension + Incremental Synthesis

### 10.1.1 MICD diperluas (bukan database synthesis terpisah)

```text
.target/database/
├── metadata.mdb  source.mdb  symbol.mdb  ast.mdb  types.mdb  graph.mdb
├── elaboration.mdb
├── sir.mdb       synthesis.mdb  netlist.mdb
├── technology.mdb  timing.mdb  constraints.mdb
├── diagnostics.mdb
└── cache/  lexer/ parser/ semantic/ elaboration/ synthesis/ mapping/ timing/
```

### 10.1.2 Incremental synthesis

Bukan sekadar incremental compilation — **synthesis ikut incremental**:

```text
A ──┐
B ──┤
    ├── TOP        user mengubah module C
C ──┤
D ──┘
```

```text
C (berubah) → affected nodes → affected modules → affected SIR
            → affected synthesis region → affected netlist
```

Modul tak berubah → SIR/netlist-nya di-cache content-addressed (hash `IrDesign`/`SirModule`) → tidak di-lower/opt/map ulang.

## 10.2 CLI `mivon synth`

Nama utama **`synth`** (nama lama `msynth` tetap berfungsi sebagai alias).

```text
mivon synth --top opentitan_top
mivon synth --preset generic | fpga | asic | custom
mivon synth --preset asic --lib sky130.lib
mivon synth --constraint chip.mcs
mivon synth counter.sv --top counter --emit-mvnet --report-util
mivon synth counter.sv --dump-sir            # SIR sebelum optimasi
mivon synth counter.sv --dump-sir-opt        # SIR setelah optimasi
mivon synth counter.sv --dump-netlist
mivon synth counter.sv --top counter --tech-map          # LUT6/CARRY4/FF (phase 4)
mivon synth counter.sv --top counter --preset asic --lib examples/synth/generic.lib --tech-map  # sel library ASIC (phase 7)
mivon synth alu.sv --top alu --tech-map --timing \
  --constraint chip.mcs                                 # STA + area (phase 5)
mivon synth --check-only rtl/                # hanya SYN subset check
mivon synth counter.sv --opt speed --lut-merge on
mivon synth mux2.sv --top mux2 --preset asic --lib examples/synth/generic.lib --tech-map --equiv  # RTL vs netlist (Z3, COMP-16 tahap 1)
mivon synth mux2.sv --top mux2 --preset asic --lib examples/synth/generic.lib --tech-map --power  # power report → mux2.power.rpt (leakage/internal/switching/total mW)
mivon synth top.sv --top top --incremental                          # hanya re-synth modul yang berubah + affected region
```

| Flag | Fungsi |
|------|--------|
| `--preset` | generic / fpga (default) / asic / custom |
| `--lib` | file `.lib` (wajib untuk preset asic) |
| `--constraint` | file `.mcs` (dipakai `--timing`; default period 10ns) |
| `--check-only` | analisis sintesizability SYN-1..9 tanpa netlist |
| `--dump-sir` / `--dump-sir-opt` / `--dump-netlist` | debugging per tahap |
| `--emit-mvnet` / `--emit-verilog` | netlist `.mvnet` / `netlist.v` |
| `--tech-map` | mapping LUT6/CARRY4/FF → `<top>.tech.v/.json/.mvnet` (phase 4) |
| `--timing` | STA + area → `<top>.timing.rpt` / `<top>.area.rpt` (phase 5) |
| `--report-util` / `--report-json` | report utilisasi |
| `--equiv [BOUND]` | equivalence check RTL↔netlist via Z3 (`mivon-formal`) |
| `--opt area\|speed` | tujuan optimasi |

Tool lain: `mivon mimpl` (P&R FPGA) dan `mivon msta` (STA) — membaca `.mvnet` hasil `synth`. `--timing` menyediakan STA penuh di `synth` itu sendiri (WNS/TNS/critical path), `msta` menyusul untuk jalur netlist mandiri.

**Timing & area (phase 5, crate `mivon-timing`):** model delay deterministik (LUT6 0.30 ns, CARRY4 0.05×width, fanout 0.05/load, clk→q 0.50, setup 0.20; input/output delay dari `.mcs`) sehingga critical path bisa dihitung ulang manual. Verifikasi: alu → `WNS +5.60` (arrival 3.40 = 2.0 input_delay + 0.8 CARRY4 + 0.35 LUT + 0.15 CONCAT + 0.10 BUF), counter → `WNS +4.35` (9 endpoint). Constraint: `clock clk { period = 10ns; }`, `input_delay 2ns;`, `output_delay 1ns;`, `max_fanout 32;`, `false_path { from = rst; }`, `multicycle_path 2 { from = reg_a; to = reg_b; }` — contoh di `examples/synth/chip.mcs`.

## 10.3 `.mv` sebagai Source Language

`.mv` (Mivon HDL) adalah source language utama; SystemVerilog tetap sebagai **format interop**:

```text
design.mv ──► Mivon Compiler ──► SIR ──► Synthesis
     │
     └──────────► .sv  (compatibility backend, `mgen` — tetap ada)
```

Catatan penting: saat ini `.mv` di-transpile **in-memory** ke AST SV lalu di-elaborasi menjadi `IrDesign` — tanpa file `.sv` di disk. Karena SIR dibangun dari `IrDesign`, jalur `.mv → SIR` **sudah efektif tercapai** tanpa melewati file `.sv`. `.sv` hanya format output/kompatibilitas.

## 10.4 GUI (mivon-gui)

Workspace synthesis baru:

```text
Mivon
├── Project  Sources  Hierarchy  Diagnostics  Simulation
├── Synthesis
│   ├── Overview   (target, technology, cells, registers, area)
│   ├── RTL        (SIR)   Optimization   Technology
│   ├── Timing     (WNS/TNS bar, critical path)   Area
│   └── Netlist    (schematic)
└── MICD
```

**Critical Path Graph yang dapat diklik:**

```text
FF128 → U2381 ADD → U8821 MUX → U9912 NAND → FF991
```

Render via `netlist.json` + panel `Schematic` (reuse canvas dependency.rs).

## 10.5 Struktur Crate & File (1 file = 1 tanggung jawab)

```text
crates/mivon-sir/          ← IR tengah synthesis (SUDAH ADA, fase 1)
  src/sir.rs               data model (SirModule/SirNode/SirRegister)
  src/lower.rs             lowering IrDesign → SirModule
  src/print.rs             dump teks (--dump-sir)

crates/mivon-synth/        ← pass manager + optimasi + mapping
  src/pass.rs              trait SynthPass + SynthPipeline + preset
  src/opt/                 const_prop.rs · dce.rs · cse.rs · boolean.rs
                            mux.rs · arith.rs · width.rs · fsm.rs
  src/subset.rs            analisis sintesizability (SYN-1..9) [S1, ada]
  src/techmap.rs           dispatcher mapping (device abstraction)

crates/mivon-netlist/      ← netlist hasil mapping (dipisah dari mivon-synth)
  src/net.rs  cell.rs  pin.rs  wire.rs  graph.rs  emit.rs

crates/mivon-tech/         ← device abstraction
  src/generic.rs  fpga.rs  asic.rs  liberty.rs  timing.rs  arch.rs

crates/mivon-timing/       ← STA + .mcs (bisa digabung ke mivon-impl dulu)
crates/mivon-area/         ← estimasi area
crates/mivon-backend/      ← emisi netlist.v / netlist.json / edif

crates/mivon-impl/         ← P&R + STA tools (mimpl/msta)
crates/mivon-tools/        ← CLI synth.rs (tool `synth`)
```

> Pemisahan dilakukan bertahap agar tidak menunda nilai: `mivon-sir` sudah menjadi crate terpisah (fase 1). `mivon-netlist`/`mivon-tech` dipisah dari `mivon-synth` saat phase 3/4 (SYNTHESIS.md v0.2 — lihat roadmap §19).

## 10.6 Roadmap Bertahap

Mengikuti urutan implementasi (fondasi IR benar dulu — jangan langsung technology mapping ASIC):

| Phase | Cakupan | Deliverable | Verifikasi |
|-------|---------|-------------|------------|
| **1** ✅ | RTL → SIR | `mivon-sir` (sir.rs/lower.rs/print.rs) + `--dump-sir` | `counter.sv` → SIR node ADD/EQ/MUX + register d/q/clk/rst benar; unit test 9 |
| **2** ✅ | SIR optimizer | `pass.rs` (SynthPass trait + SynthPipeline + preset + fixed-point) + `opt/` (const_fold, arith, width, mux, cse, dce) + `--dump-sir-opt`/`--preset` | `counter.sv` 7→5 node (CONCAT fold, NOT push-through-MUX); `alu_opt.sv` `(a&0)|(b&FF)|~~a → a\|b`, `(a+0)+(b*4) → a+(b<<2)`; width opt: 8-bit add → 4-bit when output 4-bit; unit test 29 + 9 mivon-sir + 4 width; full workspace 34 suite EXIT=0 |
| **3** ✅ | SIR → generic netlist | `mivon-netlist` crate (net.rs/cell.rs/lower.rs/graph.rs/emit.rs/json.rs) + emit `.mvnet`/`netlist.v`/`netlist.json` + `--dump-netlist`/`--emit-netlist` | **sim netlist = sim RTL**: counter netlist → `TB_COUNT 10` (sama dgn RTL), alu_opt netlist → `y=7 z=19`; DAG 1-driver/N-load + deterministik; unit test 11 + regresi space-separated di mivon-tests; full workspace 36 suite EXIT=0 |
| **4** ✅ | generic tech mapping | LUT cut (n≤6 → LUT6 init), carry chain, AIG dekomposisi, resubstitution + DCE | **`alu.sv` → LUT 8, CARRY4 2, FF 0** (mux chain `case` → 1 LUT6 per bit); sim tech netlist = sim RTL (alu `2 11 13 9` = RTL, counter `1 2 3 15`); unit test 41 mivon-synth; full workspace 40 suite EXIT=0 |
| **5** ✅ | timing + area | `mivon-timing` crate (constraint.rs/timing.rs/area.rs) + constraint `.mcs` + `--timing`/`--constraint` | **WNS/TNS/critical path benar (manual)**: alu `WNS +5.60` (arrival 3.40 = 2.0 in_delay + 0.8 CARRY4 + 0.35 LUT + 0.15 CONCAT + 0.10 BUF); counter `WNS +4.35`, 9 endpoint (8 FF + 1 out); unit test 9 mivon-timing + e2e phase5 3; full workspace 42 suite EXIT=0 |
| **6** ✅ | Liberty (`.lib`) | parser subset → `mivon-tech/liberty.rs` → `.mdb` (deterministik, ala `.mvnet`) | `generic.lib` 4 sel (NAND/NOR/INV/DFF) area+timing arc benar; unit test 8 mivon-tech (parse + mdb roundtrip); full workspace 42 suite EXIT=0 |
| **7** ✅ | ASIC cell library mapping | `arch_for("asic")` → `AsicArch` (K=2 gate, ripple, tanpa carry chain) + `tech_map_with_library` (boolean BitFn → sel Liberty INV/NAND2/NOR2 universal set + DFF; AND2/OR2/XOR2/MUX2 di-compose; output port via Concat; reset via DffR) | `--preset asic --lib generic.lib` → netlist sel library (INV/NAND2/NOR2/DFF) sim = RTL (e2e `asic_cell_library_netlist_sim_equals_rtl`, counter 8-bit count=30); unit test mivon-synth + mivon-tests; full workspace 1376 suite EXIT=0 |
| **8** ✅ | FPGA P&R + STA | `mivon mimpl` (place grid + route wire delay → `.routed.mvnet` + `.place.rpt`); `mivon msta` (STA mandiri → `.timing.rpt` + `.area.rpt`) | e2e mimpl_e2e + msta_e2e: routed sim = RTL, WNS/TNS benar (alu 5.60 ns dengan chip.mcs) |
| **9a** ✅ | Power analysis | `mivon synth --preset asic --lib <lib> --tech-map --power` → `<prefix>.power.rpt` (leakage + internal + switching, mW, dari Liberty `leakage_power` + pin capacitance + switching activity) | e2e `asic_power_mux2`: leakage=0.007mW (14 cell × 0.5µW), total = internal+switching+leakage; unit test mivon-tools power.rs; full workspace 1381 suite EXIT=0 |
| **9b** ✅ | Incremental synthesis | `mivon synth --incremental` → cache SIR + netlist per modul ke node_cache/PrecompiledDb; deteksi perubahan via content_hash; BFS affected region via depends_on/depended_by; hanya re-synth affected modules | e2e `synth_phase9_incremental`: set_module_hash deteksi perubahan, compute_affected_region BFS benar, precompiled_db roundtrip; 5 unit test lolos |
| **10** | Retiming / register balancing | Pindahkan register untuk menyeimbangkan stage pipelining | Belum diimplementasi |

**Status:** Phase 1 (RTL→SIR), Phase 2 (SIR optimizer **dengan WidthOpt bit-width**), Phase 3 (SIR → generic netlist), Phase 4 (generic tech mapping), **Phase 5 (timing + area)**, **Phase 6 (Liberty parser)**, **Phase 7 (ASIC cell library mapping)**, **Phase 8 (FPGA P&R `mimpl` + STA `msta`)**, **Phase 9a (power analysis `--power`)**, & **Phase 9b (incremental synthesis `--incremental`)** selesai — `mivon-sir` + `mivon-synth` (pass manager + 6 pass optimizer **termasuk WidthOpt** + `--dump-sir-opt`/`--preset`) + `mivon-netlist` (lowering SIR → netlist 1-driver/N-load + `--dump-netlist`/`--emit-netlist`) + `--tech-map` (LUT cut / CARRY4 / resubstitution / DCE, detail di §12; **6-input LUT selalu di-tie penuh** agar preset `asic` K=2 tidak floating input) + `mivon-timing` (STA `--timing` + constraint `.mcs` `--constraint`, detail di §15-16) + `mivon-tech/liberty.rs` (parser Liberty subset: library/cell/pin/timing arc + `save_mdb`/`load_mdb` `.libmdb`, detail di §12) + `mivon-tech/asic.rs` (`AsicArch`) + CLI `mivon mimpl` / `mivon msta` / `mivon synth --incremental`. Loop verifikasi tertutup: netlist & netlist ter-map yang di-emit **disimulasikan engine Mivon** (sama dgn sim RTL) **+ dicek ekuivalensi RTL ↔ netlist via Z3** (`mivon synth --tech-map --equiv`, COMP-16 tahap 1, kombinational) **+ power analysis** (`mivon synth --tech-map --power`, leakage/internal/switching mW) **+ incremental synthesis** (`mivon synth --incremental`, cache per modul via node_cache/PrecompiledDb, hanya affected region di-re-synth). Fondasi S1 sebelumnya (SYN check + netlist pra-map + `.mvnet` + report utilisasi) tetap ada.

**F40 — dua perbaikan engine inti (berdampak luas, ditemukan saat validasi fase 4):**

1. **Async reset edge memicu `Process::Sequential`** — `always_ff @(posedge clk or negedge rst_n)` TIDAK pernah fire saat negedge rst_n (`trigger_sensitive_processes` mengabaikan `reset`). Reset yang terjadi ANTARA dua clock edge tak diterapkan → FF tanpa init tetap X/z → `count+1` = X → counter stuck 0. Fix di `scheduler/event.rs`: trigger juga pada edge signal reset (polaritas dari `ResetInfo.polarity`, hanya reset async `r#async`). Transisi X→0 di t=0 juga dianggap negedge (TB yang set reset aktif di t=0 tanpa edge kini berfungsi).

2. **Initializer port ANSI** — `output reg [7:0] b = 8'h2A` legal di SV tapi token `=` tidak di-parse `parse_port_list` → `expected RParen` → module gagal parse (E3001). Fix: parser `parse_port_list` membaca `= expr` ke field baru `Port.init_expr` (mivon-ast) + elaborator membuat `Process::Initial` (setara `reg b = 8'h2A;`).

Keduanya di-cover unit test baru di mivon-tests (`test_async_reset_edge_triggers_sequential`, `test_port_ansi_initializer`).

**Exit criteria per phase:** `cargo test --workspace` hijau + e2e contoh di `examples/synth/` (SIR/netlist/report di-commit sebagai golden).

## 10.7 Contoh End-to-End

`examples/synth/counter.sv` (counter 8-bit, SYNTHESIS.md):

```systemverilog
module counter #(parameter WIDTH = 8)(
    input  logic clk, rst_n, enable,
    output logic [WIDTH-1:0] count
);
    always_ff @(posedge clk or negedge rst_n) begin
        if (!rst_n)        count <= '0;
        else if (enable)   count <= (count == 99) ? '0 : count + 1;
    end
endmodule
```

```shell
# 1. Synthesis + dump SIR
mivon synth counter.sv --top counter --dump-sir --emit-mvnet --report-util
#    → SIR node ADD/EQ/MUX + register; counter.mvnet; util report

# 2. Constraint
cat > counter.mcs <<'EOF'
clock clk { period = 10ns; }
input_delay 2ns;
output_delay 2ns;
EOF

# 3. Place & Route + 4. STA (tool mandiri phase 8)
mivon mimpl counter.sv --top counter --grid 64x64 --report-timing --constraint counter.mcs
#    → counter.routed.mvnet + counter.place.rpt + counter.timing.rpt
mivon msta counter.sv --top counter --constraint counter.mcs
#    → counter.timing.rpt + counter.area.rpt (WNS/TNS/critical path)

# 5. Gate-level simulation (timing) — engine Mivon sendiri
mivon sim counter.synth.v --top counter --sdf counter.synth.sdf -T 1000

# 6. Equivalence check (Z3) — RTL vs netlist hasil synth
mivon synth counter.sv --top counter --equiv 20
```

## 10.8 Keterbatasan & Pekerjaan yang Ditunda (jujur)

1. **Bukan fab-grade QoR** — optimasi/STA sederhana dibanding Vivado/DC. Tujuannya: workflow benar, report familier, loop sim↔synth tertutup.
2. **P&R ASIC tidak disediakan** — ASIC sampai netlist + STA (library-based).
3. **Subset sintesizability** — konstruk dinamis (queue, dynamic array, class, assertion temporal di DUT) ditolak di SYN check.
4. **Multi-clock & CDC** — STA mendukung banyak clock; analisis CDC otomatis menyusul (sudah ada `--cdc-report` terpisah di simulator).
5. **X-propagation pasca-synthesis** — gate-level sim memakai engine yang sama; X/Z di LUT via init-table dengan xprop (reuse).
6. **Primitif gate SV** — parser perlu menerima `and/or/not/xor/buf` + sel library (`LUT6/FDRE/...`) sebagai modul fallback saat sim netlist (S6).
7. **Lowering SIR fase 1** — `iff` kompleks (bukan signal tunggal), part-select dinamis, `**`, `Dist`, `case inside` (label rentang), dan `inout` (tristate diperlakukan sebagai input sementara) dicatat di `LowerResult.skipped` (bukan disalah-lower); dukungan penuh menyusul.

## 10.9 Ringkasan

Desain ini memberi Mivon **flow synthesis lengkap ala Vivado** dengan pendekatan yang hemat dan benar-arah:

- **100% reuse elaborator** (`IrDesign`) — width/clock/reset sudah final.
- **SIR node-based** (`mivon-sir`) sebagai IR tengah — fondasi yang memungkinkan optimasi serius tanpa melawan syntax (mengikuti pola Yosys/ABC).
- **Pass manager + preset** — pipeline terkomposisi, bukan hardcode.
- **Device abstraction** (`mivon-tech`) — Generic/FPGA/ASIC/Custom.
- Netlist deterministik ber-traceability (`.mvnet`/`netlist.v`), laporan utilisasi & timing ala Vivado, **loop verifikasi tertutup** (sim + Z3 equiv + STA).
- **MICD diperluas** untuk incremental synthesis (SIR/netlist/tech di-cache per modul).

Fase 1 (RTL→SIR) selesai; phase 2–9 mengikuti roadmap §19 — menutup celah COMP-10 dan ENT-33 dari AUDIT.md.

*Draf desain v0.2 — mengadopsi arsitektur SIR + pass manager + preset.*
