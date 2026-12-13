# 10 — Observability & Debugging

Bagian ini adalah **keunggulan utama** Mivon dibanding emulator biasa. Guest
berjalan di atas hardware yang bisa diamati sampai level sinyal.

## Lima sistem observability

### 1. Signal Inspector

Melihat perubahan signal dan hierarchy RTL.

- Telusuri hierarchy module → instance → signal.
- Lihat nilai per waktu/clock cycle.
- Lompat dari nilai signal ke source RTL (`file:line:col`).

### 2. Transaction Analyzer

Analisis transaksi bus, DMA, memory, dan peripheral.

- Transaksi AXI/AHB/APB/picorv32-style.
- Read/write MMIO, burst, error response.
- DMA transfer dan akses memory controller.

### 3. CPU Execution Inspector

Instruction, register, privilege, exception, dan pipeline state.

- Trace instruksi (PC, opcode, operand, efek).
- Register dan CSR per langkah.
- Privilege level, exception, interrupt yang masuk.

### 4. System Profiler

Clock cycles, memory latency, device utilization, dan bottleneck.

- Distribusi waktu per komponen.
- Hot path (fetch, decode, memory, device).
- Utilisasi bus dan device.

### 5. Execution Recorder

Deterministic recording, replay, checkpoint, dan failure reproduction.

## Recording architecture

Recording **bukan** sekadar video layar. Data yang disimpan:

- Simulation timestamp.
- Clock cycle.
- Signal transitions.
- CPU architectural state.
- Bus transactions.
- Device events.
- Interrupt events.
- Memory modifications.
- Input events.
- Snapshot checkpoints.

Video/GUI hanya **visualisasi** dari data tersebut. Sumber kebenaran adalah
trace terstruktur.

## Format trace

Prinsip:

1. **Structured, bukan teks bebas.** Field bernama, bukan log grep-able.
2. **Versioned.** Perubahan format menaikkan versi; replay menolak versi tak
   dikenal dengan pesan jelas.
3. **Deterministik.** Urutan event stabil; tidak bergantung scheduling host.
4. **Bisa di-stream.** Rekaman panjang tidak harus dimuat seluruhnya ke RAM.
5. **Bisa dipotong.** Window waktu/komponen tertentu bisa diekspor.

Contoh kerangka (bukan skema final):

```
trace {
  version, machine, arch, exec_mode, seed
  events[] {
    cycle, sim_time,
    kind: signal|bus|cpu|device|irq|mem|input|checkpoint,
    payload,
    backptr: file:line:col
  }
}
```

## Replay

- Replay memakai urutan event tersimpan + snapshot checkpoint.
- Input host (keyboard, disk, network) diputar ulang dari rekaman, bukan dari
  host saat replay.
- Snapshot memungkinkan lompat ke checkpoint terdekat, lalu step deterministik.
- Bug yang tidak bisa direproduksi dianggap belum selesai: recorder harus cukup
  untuk mereproduksinya.

## Cross-layer debugger

Identitas Mivon: menelusuri satu fenomena lintas lapisan.

```
Guest OS
   │  (driver menulis register)
   ▼
Bus / MMIO
   │  (transaksi ke alamat 0x10000000)
   ▼
Device RTL
   │  (state machine UART)
   ▼
Signal RTL
   │  (uart_tx, tx_busy)
   ▼
Source RTL
      uart.sv:143
```

Setiap langkah harus bisa dijawab:

- Apa yang ditulis guest, ke alamat apa?
- Transaksi bus apa yang dihasilkan?
- Device RTL merespons bagaimana?
- Signal mana yang berubah?
- Di baris source mana logika itu berada?

## GUI

GUI adalah **view-model** di atas observability API:

- Menampilkan hierarchy, waveform, trace, register, memory.
- Tidak menyimpan state sendiri yang bisa menyimpang dari runtime.
- Setiap nilai yang tampil harus berasal dari state/engine nyata; bila sumber
  belum ada, tampilkan empty-state jujur, bukan angka dummy.

## Hubungan dengan validasi

Trace dan replay adalah input untuk differential testing
([11-validation-roadmap.md](11-validation-roadmap.md)):

- Bandingkan trace VM vs RTL simulation vs FPGA.
- Cari divergensi pertama (first divergence), bukan hanya "hasil akhir beda".
- Simpan trace sebagai artefak regresi.

## Status implementasi

| Fitur | Status |
| --- | --- |
| Dump MHIR / memory map | ✅ |
| Debugger RTL (step, breakpoint, watchpoint, timeline) | ✅ (`mivon-simulator/debugger`) |
| Snapshot mesin | ✅ |
| Trace terstruktur native | ✅ |
| Replay penuh | ✅ |
| Transaction analyzer bus | ✅ |
| System profiler terpadu | ⏳ |
| GUI observability | ⏳ (dasar ada) |
