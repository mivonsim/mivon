# 14 — VM 43–50: Device Tree s/d Reports

---

## 43 — Device Tree

**Fungsi:** representasi perangkat dan koneksi.

```
┌─ DEVICE TREE ───────────────────────────┬─ INSPECTOR ────────────────────┐
│ [Expand] [Collapse] [Export DTB]        │ Node: /soc/uart@10000000       │
├─────────────────────────────────────────┤ compatible: ns16550a           │
│ /                                       │ reg: 0x10000000, 0x1000        │
│ ├─ cpus                                 │ interrupts: <10>               │
│ │  └─ cpu@0 (riscv)                     │ clocks: sys_clk                │
│ ├─ memory@80000000 (128 MB)             │ status: okay                   │
│ └─ soc                                  │                                │
│    ├─ uart@10000000                     │ [Open in source]               │
│    ├─ gpio@10001000                     │                                │
│    └─ timer@10002000                    │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Tree node perangkat dengan alamat; expand/collapse.
- Inspector properti node (compatible, reg, interrupts, clocks, status).
- Mode teks (DTS) dan tree; export desain tombol (`device-tree.dtb`).
- Sumber: hardware model / file DTB nyata.

---

## 44 — Boot Manager

**Fungsi:** boot firmware dan sistem operasi.

```
┌─ BOOT MANAGER ──────────────────────────┬─ INSPECTOR ────────────────────┐
│ Boot source: [firmware.bin ▾]           │ Boot image                     │
│ Load addr:   0x8000_0000                │ file: firmware.bin             │
│ Entry:       auto                       │ size: 16 KB                    │
│ [Boot] [Reset] [Open serial]            │ load: 0x80000000               │
│                                         │ entry: 0x80000000              │
│ Boot stages                             │ checksum: OK                   │
│ 1 ROM stub      done                    │                                │
│ 2 firmware      done                    │ [View log]                     │
│ 3 OS kernel     running                 │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Konfigurasi sumber boot, load address, entry point.
- Daftar tahap boot dengan status nyata dari runtime log.
- Tombol Boot/Reset dan buka serial console (di Runtime Monitor).

---

## 45 — Storage Manager

**Fungsi:** virtual disk dan storage.

```
┌─ STORAGE MANAGER ───────────────────────┬─ INSPECTOR ────────────────────┐
│ [+ Attach disk] [Detach]                │ Disk: disk0                    │
├─────────────────────────────────────────┤ type: raw                      │
│ Device  Type  Size   Used   Interface   │ size: 16 MB                    │
│ disk0   raw   16 MB  1.2MB  virtio-blk  │ used: 1.2 MB                   │
│ disk1   qcow  64 MB  0      virtio-blk  │ interface: virtio-blk          │
│                                         │ path: images/disk0.img         │
│                                         │ read/write: 124 / 88 sectors   │
│                                         │ [Mount] [Detach]               │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Daftar virtual disk: tipe, ukuran, terpakai, interface.
- Inspector detail + statistik I/O dari runtime (bila berjalan).

---

## 46 — Network Manager

**Fungsi:** virtual networking.

```
┌─ NETWORK MANAGER ───────────────────────┬─ INSPECTOR ────────────────────┐
│ [+ Add NIC]                             │ NIC: eth0                      │
├─────────────────────────────────────────┤ mac: 02:00:00:00:00:01         │
│ NIC   Backend  Link  RX      TX         │ backend: user (SLIRP)          │
│ eth0  user     up    1.2 KB  340 B      │ link: up                       │
│ eth1  tap      down  0       0          │ ip: 10.0.2.15                  │
│                                         │ rx/tx packets: 12 / 4          │
│                                         │ [Capture packets]              │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Daftar NIC: backend, status link, byte RX/TX.
- Inspector: MAC, IP, statistik paket.
- Bila network belum didukung → empty state jujur (bukan simulasi palsu).

---

## 47 — Runtime Monitor

**Fungsi:** monitoring runtime VM.

```
┌─ RUNTIME MONITOR ───────────────────────┬─ INSPECTOR ────────────────────┐
│ Mode: RTL-Accurate · cycles 1240        │ VM: vm0                        │
│ [▶ Start] [⏸ Pause] [⏭ Step] [⟲ Reset]  │ pc: 0x80000010                 │
├─────────────────────────────────────────┤ sp: 0x8000ff00                 │
│ CPU register                            │ cycles: 1240                   │
│ x0=0  x1=0x80000000 x2=0x8000ff00 ...   │ instructions: 412              │
│                                         │ interrupts: 2                  │
│ Console                                 │ mode: rtl-accurate             │
│ > OpenSBI v1.0                          │                                │
│ > boot: firmware loaded                 │ [Inspect state]                │
│                                         │                                │
│ Recent events                           │                                │
│ 1240 cyc  uart tx 'O'                   │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Kontrol runtime (start/pause/step/reset) + badge mode & akurasi.
- Register CPU live, console output, event runtime terakhir.
- Sinkron dengan Waveform/Replay untuk mode RTL-accurate.

---

## 48 — Hardware Debugger

**Fungsi:** register, memory, interrupt inspection.

```
┌─ HARDWARE DEBUGGER ─────────────────────┬─ INSPECTOR ────────────────────┐
│ [Registers] [Memory] [Interrupts] [Bus] │ Address: 0x8000_0010           │
├─────────────────────────────────────────┤ value: 0x0000_0013             │
│ Memory @ 0x80000000                     │ region: RAM                    │
│ 80000000: 97 02 00 00 13 00 00 00       │ written by: firmware           │
│ 80000008: 6f f0 00 00 00 00 00 00       │                                │
│                                         │ [Set breakpoint]               │
│ Interrupts                              │ [Go to PC]                     │
│ IRQ 10 uart0   pending   count 2        │                                │
│ IRQ 12 timer0  clear     count 1        │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Tab dalam canvas: Registers, Memory (hex dump), Interrupts, Bus trace.
- Klik alamat/nilai → inspector.
- Breakpoint pada PC/alamat memory; step instruksi/cycle.

---

## 49 — VM Snapshots

**Fungsi:** save, restore, dan checkpoint.

```
┌─ VM SNAPSHOTS ──────────────────────────┬─ INSPECTOR ────────────────────┐
│ [📷 Save snapshot]                      │ Snapshot: boot-ok              │
├─────────────────────────────────────────┤ created: 12:05:10              │
│ Name       Created     Cycles  Size     │ cycles: 840                    │
│ boot-ok    12:05:10      840   1.2 MB   │ pc: 0x80000040                 │
│ pre-irq    12:05:22     1240   1.3 MB   │ size: 1.2 MB                   │
│                                         │ mode: rtl-accurate             │
│                                         │ hw rev: r12                    │
│                                         │ [Restore] [Delete] [Compare]   │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Daftar snapshot: nama, waktu, cycles, ukuran.
- Aksi save/restore/delete/compare (dengan konfirmasi).
- Inspector menunjukkan mode & revision hardware saat snapshot diambil, region memori, dan state device MMIO yang tersimpan (`MIVSNAP1` v2).

---

## 50 — VM Reports

**Fungsi:** runtime performance dan diagnostic report.

```
┌─ VM REPORTS ────────────────────────────┬─ INSPECTOR ────────────────────┐
│ Run: vm0 · rev r12 · mode rtl-accurate  │ Report                         │
│ [Export] [Copy summary]                 │ status: completed              │
├─────────────────────────────────────────┤ cycles: 1240 · instr: 412      │
│ Summary                                 │ mode: rtl-accurate             │
│   state: completed · cycles: 1240       │ boot: firmware → OS running    │
│   instructions: 412 · interrupts: 2     │ warnings: 0                    │
│   mode: rtl-accurate                    │ uptime: 1.2 us                 │
│ Boot                                    │                                │
│   firmware: OK · kernel: running        │                                │
│ Diagnostics                             │                                │
│   (tidak ada error)                     │                                │
└─────────────────────────────────────────┴────────────────────────────────┘
```

- Ringkasan run VM: state, cycles, instruksi, interrupt, mode, boot stages.
- Daftar error/warning runtime.
- Export laporan — tombol `Export vm_report.txt` (lihat Status implementasi).

## Status implementasi

- ✅ Implementasi P4 selesai untuk Device Tree, Boot, Storage, Network, Runtime Monitor, Hardware Debugger, Snapshots, Reports.
- Device Tree: mode Tree/DTS, expand/collapse, export FDT ke `device-tree.dtb` (`FdtBuilder`).
- Boot: scan ELF/raw `.bin`/ISO (ISO valid tapi runtime GUI baru mendukung ELF/raw `.bin`), boot stage nyata dari `VmRuntime`.
- Storage: daftar image dari config machine; statistik sektor baca/tulis dari runtime block device (P8), nilai `used` = blok teralokasi (mendukung sparse image).
- Network: empty state jujur bila `[network] controller` belum dikonfigurasi.
- Runtime Monitor + Hardware Debugger: register file 32 reg, PC/SP, console, recent events, breakpoint, hex dump memori, bus trace, IRQ list; mode efektif selalu `FUNCTIONAL`/`DEBUG`.
- Snapshots: simpan `.mivsnap` + metadata `.json` (`mode`, `hw_rev`), restore, hapus (konfirmasi dua klik), compare delta cycles/steps/size.
- Reports: export `vm_report.txt` berisi ringkasan runtime + hardware model.
- P7 ✅ Runtime Monitor/Hardware Debugger/Storage: console menerima output UART MMIO (append, cap 64 KiB); tab Interrupts menampilkan garis IRQ device (CLINT timer=7/soft=3, PLIC/block external=11) + pending + rising-edge total; Storage menampilkan state block device + hitungan akses register; Reports memuat `[runtime_devices]`. Batasan jujur: state device belum disnapshot; statistik sektor dilacak, nilai `used` kini dilacak sebagai blok teralokasi.
- P8 ✅ Snapshots/Debugger/Storage: format `MIVSNAP1` v2 menyimpan state device MMIO (UART/CLINT/PLIC/block) + hitungan akses; halaman Snapshots menampilkan daftar device tersnapshot di inspector dan delta jumlah device di Compare. Tab Interrupts menjelaskan jalur IRQ (UART→PLIC src 10, block→PLIC src 1, PLIC→external 11). Block device melaporkan statistik sektor baca/tulis (`sektor rN wM`) dan command Write benar-benar menulis sector ke image. Batasan jujur: nilai `used` storage kini dilacak sebagai blok teralokasi (sparse image); decode MMIO claim/threshold PLIC masih memakai peta internal yang sama dengan enable.
