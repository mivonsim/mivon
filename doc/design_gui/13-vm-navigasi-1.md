# 13 — VM 35–42: Overview s/d Clock & Reset

---

## 35 — VM Overview

**Fungsi:** status virtual machine.

```
┌─ VM OVERVIEW ───────────────────────────┬─ INSPECTOR ────────────────────┐
│ ┌ VM ─────────────┐ ┌ Runtime ──────────┐│ Active VM: vm0               │
│ │ Instances   2   │ │ State    running  ││ mode: rtl-accurate           │
│ │ Running     1   │ │ Mode     rtl-acc  ││ state: running               │
│ │ Stopped     1   │ │ Cycles   1240     ││ cycles: 1240                 │
│ └─────────────────┘ └───────────────────┘│ memory: 128 KB               │
│ ┌ Hardware Model ─┐ ┌ Artifacts ────────┐│ devices: 3                   │
│ │ CPU: riscv32    │ │ hw model rev r12  ││ [Start] [Pause] [Reset]      │
│ │ RAM: 128 KB     │ │ netlist stale: no ││                              │
│ │ Bus: AXI        │ │ snapshot: 2       ││                              │
│ └─────────────────┘ └───────────────────┘│                              │
└─────────────────────────────────────────┴──────────────────────────────┘
```

- Kartu: VM, Runtime, Hardware Model, Artifacts.
- Tombol cepat Start/Pause/Reset.

---

## 36 — VM Manager

**Fungsi:** mengelola instance VM.

```
┌─ VM MANAGER ────────────────────────────┬─ INSPECTOR ────────────────────┐
│ [+ New VM] [Clone] [Delete]             │ VM: vm0                        │
├─────────────────────────────────────────┤ profile: riscv32-generic       │
│ Name  State    Mode           CPU  Mem  │ mode: rtl-accurate             │
│ vm0   running  rtl-accurate   rv32 128K │ state: running                 │
│ vm1   stopped  functional     rv32 64K  │ hw rev: r12                    │
│                                         │ snapshot: latest               │
│                                         │ [Start] [Stop] [Open Runtime]  │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Tabel instance: nama, state, mode, CPU, memori.
- Aksi: buat, clone, hapus (dengan konfirmasi), start/stop.
- Klik baris → inspector detail.

---

## 37 — Hardware Profile

**Fungsi:** konfigurasi hardware virtual.

```
┌─ HARDWARE PROFILE ──────────────────────┬─ INSPECTOR ────────────────────┐
│ Profile: [riscv32-generic   ▾] [Save]   │ Profile summary                │
├─────────────────────────────────────────┤ source: RTL elaborate chip_top│
│ CPU      riscv32  (RTL: cpu_core)       │ cpu: rv32 @ 100 MHz            │
│ RAM      128 KB   @ 0x8000_0000         │ ram: 128 KB                    │
│ ROM      64 KB    @ 0x0000_0000         │ rom: 64 KB                     │
│ Bus      AXI4-Lite                      │ bus: AXI4-Lite                 │
│ Devices  UART, GPIO, Timer              │ devices: UART, GPIO, Timer     │
│ Clock    100 MHz                        │ clock: 100 MHz                 │
│ Reset    active-low rst_n               │ reset: rst_n                   │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Form konfigurasi hardware: CPU, memory map, bus, devices, clock, reset.
- Setiap field menampilkan asal (RTL / override) agar provenance jelas.

---

## 38 — CPU Configuration

**Fungsi:** konfigurasi CPU berdasarkan RTL.

```
┌─ CPU CONFIGURATION ─────────────────────┬─ INSPECTOR ────────────────────┐
│ CPU: [cpu_core           ▾] (RTL)       │ CPU: cpu_core                  │
├─────────────────────────────────────────┤ isa: rv32i                     │
│ ISA        rv32i                        │ width: 32-bit                  │
│ Width      32-bit                       │ regs: 32                       │
│ Registers  32                           │ pc reset: 0x8000_0000          │
│ PC reset   0x8000_0000                  │ pipeline: 1-stage (RTL model)  │
│ Clock      100 MHz                      │ features: —                    │
│                                         │                                │
│ Register file (live)                    │                                │
│ x0=0 x1=0x80000000 x2=0x8000ff00 ...    │ [Open RTL]                     │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Konfigurasi ISA/lebar/register/reset PC dari model CPU RTL.
- Register file live bila VM berjalan.

---

## 39 — Memory Manager

**Fungsi:** RAM, ROM, address space.

```
┌─ MEMORY MANAGER ────────────────────────┬─ INSPECTOR ────────────────────┐
│ [Add region] [Save layout]              │ Region: RAM                    │
├─────────────────────────────────────────┤ base: 0x8000_0000              │
│ Region  Type  Base        Size  Used    │ size: 128 KB                   │
│ ROM     ROM   0x00000000   64K   2K     │ type: RAM                      │
│ RAM     RAM   0x80000000  128K  16K     │ used: 16 KB                    │
│ MMIO    MMIO  0x10000000    4K    —     │ attributes: rwx                │
│                                         │ contents: [Hex view]           │
│                                         │                                │
│                                         │ [Dump memory] [Load image]     │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Peta address space: region, tipe (ROM/RAM/MMIO), base, size, used.
- Inspector region + tombol dump hex memory (jendela terpisah di canvas).
- Data dari hardware model; tanpa model → empty state.

---

## 40 — Bus & Interconnect

**Fungsi:** AXI, AHB, APB, dan custom bus.

```
┌─ BUS & INTERCONNECT ────────────────────┬─ INSPECTOR ────────────────────┐
│ Bus: [AXI4-Lite ▾] [Add bus]            │ Transaction #42                │
├─────────────────────────────────────────┤ bus: AXI4-Lite                 │
│ Master      Slave        Proto  Trans   │ type: read                     │
│ cpu_core    uart0        APB    12      │ addr: 0x1000_0000              │
│ cpu_core    ram          AXI    88      │ data: 0x13                     │
│ cpu_core    gpio         APB     4      │ resp: OKAY                     │
│                                         │ latency: 2 cycles              │
│                                         │                                │
│                                         │ [Show in waveform]             │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Daftar master–slave, protokol, jumlah transaksi.
- Klik transaksi → inspector detail (addr, data, resp, latency).
- Diagram interconnect sederhana (opsional).

---

## 41 — Peripheral Manager

**Fungsi:** UART, GPIO, SPI, I2C, dan perangkat lain.

```
┌─ PERIPHERAL MANAGER ────────────────────┬─ INSPECTOR ────────────────────┐
│ [+ Add device] [Remove]                 │ Device: uart0                  │
├─────────────────────────────────────────┤ type: UART                     │
│ Device  Type   Base        IRQ  State   │ base: 0x1000_0000              │
│ uart0   UART   0x10000000   10  active  │ irq: 10                        │
│ gpio0   GPIO   0x10001000   11  active  │ baud: 115200                   │
│ timer0  Timer  0x10002000   12  idle    │ state: active                  │
│                                         │ tx/rx bytes: 128 / 0           │
│                                         │ [View register] [Log]          │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Tabel device: nama, tipe, base address, IRQ, state.
- Inspector detail + register/state live (bila berjalan).

---

## 42 — Clock & Reset

**Fungsi:** clock domain dan reset configuration.

```
┌─ CLOCK & RESET ─────────────────────────┬─ INSPECTOR ────────────────────┐
│ Clocks                                  │ Clock: sys_clk                 │
│ Name     Freq    Period  Source         │ freq: 100 MHz · period 10 ns   │
│ sys_clk  100MHz  10ns    RTL port       │ source: RTL port               │
│ uart_clk  1.84M  543ns   divider        │ duty: 50%                      │
│                                         │                                │
│ Resets                                  │ Reset: rst_n                   │
│ Name    Polarity     Asserted  Affected │ polarity: active-low           │
│ rst_n   active-low   no        18       │ asserted: no                   │
│                                         │ affected signals: 18           │
│                                         │                                │
│                                         │ [Show reset tree]              │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Daftar clock (frekuensi, periode, sumber) dan reset (polarity, status,
  jumlah sinyal terdampak).
- Inspector detail; tombol tampilkan reset tree.

## Status implementasi

- ✅ Implementasi P4 selesai untuk VM Manager, Hardware Profile, CPU, Memory, Interconnect, Peripherals, Clock & Reset.
- VM Manager: buat (`+ New VM`), clone, hapus (konfirmasi dua klik), filter read-only, tabel memakai data `Manager` nyata di `<project>/.mivon/machines`.
- Hardware Profile/CPU/Memory/Interconnect/Peripherals/Clock & Reset memakai `mhir::extract` + override `[[devices]]` config; transaksi bus berasal dari `MemoryMap` transaction recording runtime.
- Nilai yang tidak diekstrak dari MHIR ditampilkan `—` dengan catatan jujur: frekuensi clock, protokol bus AXI/AHB/APB, model device/IRQ pending, pipeline.
- P7 ✅ Peripherals & Interconnect: state live device dari runtime MMIO (kind/state/irq pending/reads/writes/detail) dicocokkan via base/tipe; transaksi bus MMIO ikut tercatat di bus trace. Device MHIR non-standar tetap ditandai belum punya model MMIO.
- P8 ✅ Peripherals & Interconnect: UART melaporkan IRQ pending (RX + IER ERBFI) sebagai source PLIC 10, block sebagai source PLIC 1; `MemoryMap::sync_plic_sources` menyinkronkan level device ke bit pending PLIC sehingga PLIC menaikkan garis external IRQ 11 (region PLIC diperluas ke 4 MiB standar). Detail block menampilkan statistik sektor baca/tulis; snapshot memulihkan hitungan akses register dan state device.
