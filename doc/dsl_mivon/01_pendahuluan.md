# 1. Pendahuluan — Mivon HDL (`.mv`)

**Mivon HDL** (ekstensi `.mv`) adalah bahasa deskripsi perangkat keras milik Mivon —
bahasa **baru total** dengan sintaksnya sendiri, yang **tidak** ditulis langsung
sebagai SystemVerilog. Sumber kebenaran (source of truth) ada di file `.mv`;
SystemVerilog hanyalah **output** yang di-generate otomatis oleh tool `mivon mgen`.

Tujuannya, mengikuti pendekatan Chisel/SpinalHDL terhadap Verilog:

> **Tulis desain sekali dengan bersih → generate SystemVerilog yang valid, indah,
> dan terbaca manusia → simulasi dengan Mivon (atau Verilator/VCS/Vivado).**

`mivon mgen` melakukan **source-to-source transpilation**: `.mv` di-lex, di-parse
ke AST `.mv`, di-*type-check*, lalu di-emit menjadi `.sv` + `.svh`.

```
counter.mv ──→ [lexer .mv] ──→ [parser .mv] ──→ [AST .mv] ──→ [type-check]
                                                              │
                                                              ▼
                                       [codegen] ──→ counter.svh (package/typedef)
                                          │       └─→ counter.sv  (module)
                                          ▼
                               pipeline Mivon NORMAL (parser SV → elaborasi → sim)
                               atau tool EDA lain (Verilator, VCS, Vivado)
```

## Hubungan dengan file lain

- `02_prinsip_desain.md` — 8 prinsip desain bahasa
- `03_konvensi_umum.md` — komentar, identifier, struktur file, header generate
- `04_tipe_data.md` — tipe dasar, array, struct, enum, queue, typedef
- `05_package.md` — package, import, `.mvh`
- `06_module.md` — module, port, sinyal, blok logika, statement, generate, fungsi/task, interface
- `07_testbench.md` — stimulus, assert/assume/cover, program block, coverage
- `08_class_uvm.md` — class & UVM
- `09_semantik_dan_hazard.md` — type-check E20xx, hazard E30xx/W3xxx
- `10_codegen.md` — mapping `.mv` → SV
- `11_cli_mgen.md` — CLI `mivon mgen`
- `12_contoh_roadmap_keputusan.md` — contoh lengkap, roadmap, keputusan desain, referensi
