# 8. Class & UVM — Mivon HDL

```mv
class my_test extends uvm_test {
    field count     : uint[32]
    rand field seed : uint[8]
    randc field tid : uint[4]
    constraint c { seed > 10, seed < 200 }

    func new(name : string) {
        super.new(name)
    }

    func build_phase() {
        uvm_config_db::set(this, "*.agent", "count", count)
    }

    task run_phase() {
        var seqr : uvm_sequencer
        seqr.start_item(item)
        seqr.finish_item(item)
        #100
    }
}
```

Aturan:
- `field` = variabel member; `rand field` = field `rand`; `randc field` = field `randc` (random cyclic, IEEE 1800 §18.1).
- `func` = method tanpa delay; `task` = method boleh ber-delay.
- `constraint name { ... }` 1:1 ke SV.
- Emisi: class SV standar di file `.sv`.

**Implementasi (F7):**
- `func new(...)` (constructor) di-emit tanpa tipe return; `func f() -> T`
  → `function T f(...)`, tanpa `->` → `function void f(...)`.
- Method call `obj.method(args)` (termasuk `this`/`super`) didukung;
  static scoped `pkg::func(...)` → `pkg::func(...)`.
- Delay-only `#100` (tanpa statement lanjutan) → `#100;`.
- **Argument direction** (IEEE 1800 §13.4): `in` (default), `out`, `inout`, dan
  `ref` (pass-by-reference) pada argumen func/task:

  ```mv
  func swap(ref a : logic[7:0], ref b : logic[7:0]) { ... }
  task send(ref data : logic[7:0], out ok : bit) { ... }
  func get(ref val : int) -> int { ... }
  ```

  Emisi SV: `ref logic [7:0] a`, `ref logic [7:0] b`, `ref int val`. `ref`
  hanya valid pada argumen func/task, bukan pada port module. Di panggilan,
  variabel dilewatkan tanpa prefix `ref` (`swap(x, y)`, bukan `swap(ref x)`).
- Type-check class: field/constraint/method divalidasi (E2001–E2007);
  `this`/`super`/nama method tidak divalidasi (konservatif).
- Tipe UVM bawaan (`uvm_test`, `uvm_sequencer`, `uvm_sequence_item`, ...)
  dikenal checker (F72, allowlist `UVM_KNOWN_TYPES`) — contoh UVM yang ditulis
  benar (`var`/`field` bertipe UVM + semua sinyal dideklarasikan) lolos check
  tanpa `--no-check`. Sinyal tak dikenal TETAP E2001 (typo detection tidak
  dilemahkan).

**Subset constraint (F7):** awalnya hanya ekspresi relasional/equality yang
dipisah koma (`seed > 10, seed < 200`).

**Constraint lanjutan (F12 ✅):** `inside` (nilai & range `[lo:hi]`),
`dist` (`:=` bobot-item, `:/` bobot-range), `if/else` kondisional, dan
`solve a before b` — di-emit 1:1 ke SV dan dievaluasi penuh oleh solver
constraint Mivon (domain analysis + rejection):

```mv
constraint c_adv {
    addr inside {[1:10], 20, 30},
    data dist { 0 := 1, [1:5] :/ 9 },
    if (mode == 1) { addr > 5 } else { addr < 100 },
    solve addr before data
}
```

Emisi: `if (mode == 1) { ... } else { ... }` (constraint block SV memakai
`{ }`, BUKAN begin/end). Domain analysis: nilai/range `inside` DAN `dist`
diekstrak ke `VarDomain.inside` → guided generation (bukan rejection murni —
penting untuk field lebar, mis. 32-bit). Range `[a:b]` di-parse SV sebagai
`RangeSelect` base 0; guard base memastikan `inside {x[7:0]}` (member
select asli) dievaluasi sebagai nilai tunggal, bukan rentang.

**Fix precedence ternary (F13 ✅):** `? :` di SystemVerilog precedence-nya
PALING RENDAH (di bawah `||`). Sebelumnya `Token::Question` di parser SV
tidak mengecek `min_prec`, sehingga RHS operator binary menelan ternary
sebagai ekspresi lokal: `m == 3 ? 1 : 0` ter-parse `m == (3 ? 1 : 0)`
(= `m == 1`) — assertion `assert (it.mode == 1 ? it.addr > 5 : 1)` di
`.mv` salah gagal, dan const-fold `3 == 3 ? 1 : 0` menghasilkan 0 (bukan
1). Fix: guard `0 < min_prec` pada `Token::Question` di
`crates/mivon-parser/src/expr.rs` — ternary hanya dibentuk di level
ekspresi penuh (`min_prec == 0`), di RHS binary ia di-`break` dan ditangani
loop pemanggil (LRM 1800 §11.4.11). Kini ternary di assertion/assignment/
argumen/nested berfungsi benar di SV dan `.mv`.

**Sequence UVM (F17 ✅):** Macro `uvm_do`/`uvm_do_with`/`uvm_rand_send`
dan objection (`uvm_raise_objection`/`uvm_drop_objection`) kini berfungsi
end-to-end di task `body()` class `uvm_sequence`:
- `randomize()` pada class UVM (subclass `uvm_sequence_item` dkk) memakai
  solver constraint Mivon (check builtin `randomize()` didahulukan dari
  dispatch hierarki UVM — sebelumnya `randomize not implemented`).
- `randomize() with {field_constraint}` didukung di body method class:
  inline constraint AST dievaluasi solver dengan `current_this` sehingga
  field class (`addr`) bisa diakses langsung.
- `it = new()` di method class mengisi `class_name` dari tipe deklarasi
  local (`my_item it;` di `decls` task — fix `parse_task`); tanpanya objek
  jadi "unknown class" (randomize/get_type_name gagal).
- `$sformatf` didukung di jalur AST (body method class).
- `!x.randomize() with {...}` (pola UVM) ter-parse benar: `with` melekat ke
  MethodCall dalam, `!` tetap di luar.
- `uvm_drop_objection` → count 0 → `running=false` (end-of-test).

**Phases & `run_test()` (F18 ✅):** UVM berjalan otomatis dari
`module tb; initial begin run_test("my_test"); end endmodule` — tanpa
boilerplate:
- `run_test("name")` membuat objek test, memanggil `new("uvm_test_top",
  null)`, lalu fase: `build_phase` → `connect_phase` →
  `end_of_elaboration_phase` → `start_of_simulation_phase` (sinkron
  root→children), `run_phase` (task — bisa suspend di delay, kontinuasi
  dijadwalkan event loop), dan saat semua objection turun:
  `extract_phase` → `check_phase` → `report_phase` → `final_phase`
  SEBELUM sim berhenti.
- Child component boleh punya phase walau root tidak (mis. env punya
  `connect_phase`, test tidak) — propagasi ke children SELALU dijalankan.
- `uvm_test_top` adalah handle global ke root test UVM — TB bisa baca
  field hasil (`uvm_test_top.env.drv.got`).
- `get_next_item(it)` di driver `forever begin ... end` MEMBLOKIR saat
  queue sequencer kosong (suspend + retry 1 ns, bukan spin/return item
  null) — pola driver UVM berjalan benar tanpa busy-loop.
- Komponen penuh: `uvm_env`/`uvm_agent` sekarang terdaftar sebagai
  built-in class (sebelumnya hanya test/driver/monitor/scoreboard/sequencer).

**F19–F28 (UVM lanjutan):**
- F19: `uvm_config_db` wildcard path matching + `run_test` eksplisit menang
  atas auto-detect.
- F21: `uvm_event` + `uvm_barrier` — sinkronisasi antar komponen UVM.
- F22: `uvm_subscriber` — komponen penerima broadcast `uvm_analysis_port`
  (TLM analysis).
- F23: `uvm_tlm_fifo` + `uvm_analysis_export` — buffer FIFO TLM blocking
  put/get/peek.
- F24: Handshake blocking `uvm_sequence`/`uvm_sequencer`/`uvm_driver` +
  `uvm_seq_item_port` — stimulus sequence-driven ala UVM asli.
- F25: Integrasi tombol **Generate** + dukungan `.mv` di GUI
  (`crates/mivon-gui/src/`).
- F26: Perbaikan gap `.mv`: interface lengkap, case qualifiers, fix IR fork
  premature.
- F27: Interface di simulator — instance interface + port interface + clock
  hierarkis berjalan penuh di engine.
- F28: Interface end-to-end `.mv` → SV → sim.
