# 04 — Full-System Device Architecture

Mivon membutuhkan sistem perangkat virtual yang **tidak bergantung pada satu
OS**. Pemisahan utama: **RTL hardware** vs **platform integration**.

## Subsystem

| Subsystem | Komponen |
| --- | --- |
| CPU | CPU RTL, SMP, privilege |
| Memory | RAM, ROM, cache, MMU |
| Interrupt | GIC, PLIC, PIC, APIC, interrupt routing |
| Bus | AXI, AHB, APB, PCIe |
| Storage | Virtio Block, NVMe, SD/MMC |
| Network | Virtio Net, Ethernet MAC |
| USB | USB controller dan device |
| Display | Framebuffer, display controller |
| Audio | Audio controller |
| Input | Keyboard, mouse, touchscreen |
| Power | Reset, timer, power state |
| Firmware | Boot ROM, UEFI, device tree, ACPI |

## Dua kategori perangkat

### A. RTL-native devices

Benar-benar diimplementasikan lewat RTL dan dieksekusi oleh MRR.

- CPU
- Memory controller
- Interrupt controller
- Custom SoC peripheral
- GPU RTL ketika tersedia

Kontraknya adalah **sinyal dan bus RTL asli**. Tidak ada jalan pintas host:
jika guest menulis register MMIO, perubahan state terjadi di RTL.

### B. Virtual platform devices

Disediakan lewat platform interface untuk membantu kompatibilitas guest OS.

- Virtio
- Virtual disk
- Virtual network
- Virtual USB
- Virtual display

Pemisahan ini penting: tidak semua peripheral perlu diimplementasikan ulang
dalam RTL agar platform full-system berguna. Namun:

> **Jangan mengklaim perangkat virtio sebagai implementasi RTL-native.**

Setiap perangkat — RTL maupun virtual — wajib punya kontrak eksplisit dan test.

## Kontrak perangkat

Setiap device harus mendefinisikan:

| Elemen | Wajib |
| --- | --- |
| Region MMIO | base, size, alignment, akses valid |
| Register | offset, lebar, read/write, efek samping |
| Interrupt | nomor line, level/edge, ack/EOI |
| Bus interface | AXI/AHB/APB/picorv32-style |
| Reset state | nilai awal semua register |
| Snapshot | state yang harus ikut di-snapshot |
| Back-pointer | source RTL (file/line/col) bila RTL-native |

Device yang tidak bisa memenuhi kontrak ini tidak boleh masuk ke machine
profile yang diklaim "mendukung" sebuah OS.

## Bus dan MMIO

Kontrak bus minimum yang dipakai RTL-linked CPU saat ini adalah gaya
**picorv32**:

```systemverilog
module cpu (
    input  clk, resetn,
    output mem_valid, mem_instr,
    output [31:0] mem_addr,
    output [31:0] mem_wdata,
    output [3:0]  mem_wstrb,
    input  [31:0] mem_rdata,
    input         mem_ready,
    output        trap
);
```

Saat `mem_valid && mem_ready`:

- `mem_wstrb != 0` → **write** selebar strobe ke `mem_addr`.
- `mem_wstrb == 0` → **read**, hasil di `mem_rdata`.
- Alamat di dalam region MMIO device → diteruskan ke device RTL.
- Alamat RAM/ROM → dilayani `MemoryPort`.

Bus tingkat lanjut (AXI/AHB/APB/PCIe) menyusul sebagai interconnect layer,
dengan decode dan transaksi yang bisa dianalisis
([10-observability.md](10-observability.md)).

## Memory subsystem

Guest memory berlapis: **RAM / ROM / MMIO**.

- `MemoryPort` — kontrak baca/tulis byte-granularity, little-endian.
- `RamRegion` — backing `mmap` (hugepages-ready) atau `Vec` (test).
- `MemoryMap` — daftar region, decode alamat, tolak overlap.
- `read_exact`/`write_exact` — fast path bulk untuk string ops/fetch.

Aturan:

1. Alamat di luar region → `AccessFault` (bukan diam-diam nol).
2. Write ke ROM ditolak.
3. Overlap region ditolak saat `add` — decode harus deterministik.
4. Snapshot meng-encode halaman sparse; restore meng-zero region lebih dulu.

## Interrupt

Interrupt adalah bagian kontrak device, bukan efek samping:

- **RISC-V**: PLIC/CLINT (rencana), level-sensitive, `eoi` handshake.
- **x86**: PIC 8259A (ada), APIC/IO-APIC (⏳), IDT gate.
- **ARM**: GIC (⏳).

Implementasi saat ini (x86): PIC master/slave, PIT channel 0 → IRQ0, IDT
32-bit. Implementasi RTL device: UART `irq_tx` (bit 3) dan timer `irq_timer`
(bit 4) dengan handshake `eoi` di RTL.

## Storage, network, display

| Kelas | Rencana | Catatan |
| --- | --- | --- |
| Storage | Virtio Block, NVMe, SD/MMC | Virtio = virtual platform device, bukan RTL-native |
| Network | Virtio Net, Ethernet MAC | MAC bisa RTL-native; virtio tetap virtual |
| Display | Framebuffer/VGA text (ada), GPU (⏳) | VGA text 80x25 sudah dimodelkan |
| Input | Keyboard/mouse/touch (⏳) | Dibutuhkan Android/desktop |
| Audio | Audio controller (⏳) | Prioritas rendah |

## Sandbox

Guest tidak pernah menyentuh host secara langsung:

- Semua akses host lewat boundary yang eksplisit (disk image, console, network
  backend).
- Tidak ada akses filesystem host arbitrer dari guest.
- I/O host dicatat agar replay deterministik.
- Device virtual yang melakukan I/O harus punya kebijakan izin yang jelas.

## Status implementasi

| Device | Status |
| --- | --- |
| RAM/ROM/MMIO + `MemoryPort` | ✅ |
| UART 16550 COM1 (`--serial`) | ✅ |
| VGA text 80x25 + window | ✅ |
| PIC 8259A + PIT 8254 | ✅ |
| IDT 32-bit + page fault | ✅ |
| Direct RTL Device (UART store/read, IRQ UART+timer) | ✅ |
| Virtio block/net | ⏳ |
| NVMe / SD / USB / audio / input | ⏳ |
| GIC / Generic Timer / PSCI | ⏳ |
| APIC / IO-APIC / ACPI | ⏳ |
