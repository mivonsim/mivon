# 03 — Mivon RTL Runtime (MRR)

Jantung redesign. MRR menjalankan desain RTL sebagai perangkat keras yang
benar-benar membentuk sistem virtual.

MRR adalah engine Rust yang **independen dari Virtualization Manager**: ia bisa
dipakai tanpa menjalankan manager, dan manager tidak boleh bergantung pada
detail internal MRR selain kontrak yang disepakati.

## Arsitektur internal

```
RTL SOURCE INGESTION
.sv · .svh · RTL packages · Hardware dependencies · .f file list
        │
        ▼
FRONTEND & ELABORATION
Parsing · Semantic · Hierarchy · Parameter resolution
        │
        ▼
RTL INTERMEDIATE REPRESENTATION
Netlist · Process · Signal · Dependency · Timing model
        │
        ├── Event Scheduler     (event-driven evaluation)
        ├── Cycle Scheduler     (clocked evaluation)
        ├── State Engine        (signal & memory state)
        └── Timing Engine       (simulation time & scheduling)
        │
        ▼
RTL HARDWARE EXECUTION
CPU + Memory + Interconnect + Devices
```

## Komponen

| Komponen | Tanggung jawab |
| --- | --- |
| Source ingestion | Membaca `.sv`/`.svh`, package, dependency, file list (`.f`) |
| Frontend & elaboration | Parse, cek semantik, susun hierarchy, resolve parameter |
| RTL IR | Representasi netlist/process/signal/dependency/timing |
| Event scheduler | Evaluasi event-driven (13-region semantics) |
| Cycle scheduler | Evaluasi per clock domain |
| State engine | State signal & memory yang bisa di-snapshot |
| Timing engine | Waktu simulasi, penjadwalan, propagasi delay |
| Codegen | Terjemahan IR ke kode native (opsional, tetap semantik RTL) |

## MHIR — Mivon Hardware IR

MHIR adalah lapisan **ekstraksi hardware** dari `IrDesign`: struktur yang
dibutuhkan untuk membangun machine, lengkap dengan back-pointer ke source RTL.

Isi MHIR:

- **Clock** — `posedge`/`negedge`, signal, hierarki.
- **Reset** — polaritas, sinkron/asinkron.
- **Register** — hasil inferensi FF (target NBA di proses sequential), lebar,
  clock/reset terkait.
- **Memory** — array signal, elemen, depth, dimensi, RAM/ROM.
- **Device** — instance/module, port, region MMIO, line IRQ.
- **Address map** — nama → `(base, size)`, diurutkan berdasarkan base.

Setiap node membawa `BackPointer` (`file`, `line`, `col`) agar debugger
lintas-lapisan dapat menelusuri:

```
Guest OS → MMIO → device → RTL signal → uart.sv:143
```

### Sumber alamat & IRQ

1. **Anotasi RTL** — `(* mivon_region = "mmio", base = 0x..., size = 0x... *)`
   dan `(* mivon_irq = "5" *)` pada instance.
2. **Konfigurasi** — `[[devices]]` di `.meu` atau `--addr NAME=BASE:SIZE`
   (menimpa anotasi).
3. **Heuristik nama module** — klasifikasi device (uart/timer/plic/clint/…)
   hanya sebagai petunjuk, bukan kebenaran.

Anotasi eksplisit selalu menang atas heuristik. Bila tidak ada keduanya,
region ditandai TBD — jangan menebak alamat.

### Relasi dengan IR simulator

MHIR **bukan** pengganti IR eksekusi. IR eksekusi (`mivon-ir`) dipakai engine
untuk menjalankan siklus; MHIR adalah pandangan struktural untuk membangun
machine dan menghubungkan source. Keduanya harus konsisten.

## Execution mode

Empat mode dengan kontrak semantik jelas:

| Mode | Tujuan | Karakter |
| --- | --- | --- |
| `functional` | Validasi perilaku fungsional RTL | Cepat, tetap semantik RTL |
| `cycle` | Eksekusi berbasis siklus clock | Deterministik per clock |
| `timing` | Evaluasi timing dan propagasi | Delay-aware |
| `debug` | Observasi mendalam, trace, breakpoint | Paling detail, paling lambat |

**Aturan:** functional mode tidak boleh diam-diam mengganti hardware dengan
interpreter instruksi CPU. Percepatan harus mempertahankan semantik RTL; bila
model cepat menyimpang, itu bug, bukan fitur.

## Performance architecture

RTL full-system simulation berat: OS modern berarti jutaan hingga miliaran
operasi hardware. MRR perlu:

1. Incremental evaluation.
2. Dependency-aware scheduling.
3. Parallel evaluation dengan determinisme yang terjaga.
4. Compiled RTL execution.
5. Memory state optimization.
6. Event batching.
7. Hierarchical scheduling.
8. Selective waveform generation.

Compiled execution boleh menerjemahkan IR ke kode native, tetapi hasilnya
harus mengikuti semantik RTL — bukan mengganti RTL dengan model CPU lain.

**Batasan penting:** full-system RTL simulation **tidak** otomatis menyamai
kecepatan KVM atau hardware-assisted virtualization. Target performa harus
diukur dengan workload nyata (lihat [11-validation-roadmap.md](11-validation-roadmap.md)).
Jangan menjanjikan seluruh OS berjalan interaktif sebelum benchmark
membuktikannya.

## Determinisme

Determinisme adalah prasyarat replay dan differential testing:

- Tidak ada ketergantungan pada wall-clock di dalam eksekusi guest.
- Waktu simulasi murni dari scheduler.
- Seed eksplisit untuk komponen acak.
- Urutan evaluasi stabil meski evaluasi paralel.
- Snapshot menangkap state yang cukup untuk melanjutkan secara identik.

Host hanya boleh terlibat untuk I/O (console, disk, network) — dan I/O itu
harus dicatat agar replay mereproduksi urutan yang sama.

## Realisasi saat ini

| Kapabilitas | Status | Kode |
| --- | --- | --- |
| Event-driven 13-region | ✅ | `mivon-simulator` engine |
| Cycle-based per domain | ✅ (dasar) | cycle fusion + DAG |
| MHIR extraction + dump | ✅ | `mivon-emu::mhir` |
| RTL-linked CPU | ✅ | `cpu/rtl.rs` |
| RTL device via MMIO | ✅ store+read, IRQ UART/timer | `examples/rtl/*` |
| Snapshot engine | ✅ | `snapshot.rs`, `SimCheckpoint` |
| JIT / compiled execution | ⏳ stub | `cpu/jit.rs` |
| TLB / softmmu | ⏳ | — |
| Timing model penuh | ⏳ | — |
| Parallel determinism | ⏳ | — |

## Prinsip yang tidak boleh dilanggar

1. **RTL adalah sumber kebenaran.** Model cepat diturunkan dari RTL dan harus
   bisa dibandingkan dengannya.
2. **Satu kontrak, banyak realisasi.** Interpreter/JIT/RTL-linked memenuhi
   `CpuCore` yang sama.
3. **State bisa dipindahkan.** Snapshot/replay adalah fitur kelas satu, bukan
   tambahan.
4. **Observability bukan afterthought.** Setiap transaksi dan event harus bisa
   dilacak ke source RTL.
