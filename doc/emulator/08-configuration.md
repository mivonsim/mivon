# 08 — Konfigurasi Mesin

Konfigurasi deklaratif agar pengguna tidak harus mengatur setiap hardware
secara manual. Format: **TOML**.

Konfigurasi emulator hidup di file sendiri (mis. `.meu` / `.machine.toml`) —
**bukan** section di project file `.mivon`, karena ekstensi `.mivon` dipakai
node_cache dan file list.

## Contoh konfigurasi ARM64

```toml
[machine]
name = "mivon-android-arm64"
architecture = "aarch64"
profile = "android"

[execution]
engine = "rtl"
mode = "cycle"
deterministic = true

[cpu]
implementation = "mivon-aarch64"
cores = 4
mmu = true

[memory]
ram = "4096MiB"
rom = "64MiB"

[firmware]
type = "uefi"
boot_mode = "normal"

[interrupt]
controller = "gic"

[storage]
controller = "virtio-blk"
image = "android-system.img"

[network]
controller = "virtio-net"

[display]
controller = "framebuffer"
width = 1280
height = 720

[observability]
trace = true
waveform = false
profiling = true

[rtl]
language = "systemverilog"
filelist = "rtl/soc.f"
```

> Contoh ini adalah **desain target**, bukan jaminan semua perangkat sudah
> tersedia. Firmware UEFI dan device yang dipilih harus sesuai dengan platform
> ARM64 yang benar-benar diimplementasikan.

## Bagian `[rtl]`

`[rtl]` mendeskripsikan sumber RTL yang membentuk hardware.

| Field | Arti |
| --- | --- |
| `language` | `systemverilog` (default), nanti `vhdl`, `systemc` |
| `files` | Daftar file eksplisit (opsional) |
| `filelist` | Path ke file `.f` berisi daftar file |
| `incdirs` | Include search path |
| `defines` | Macro preprocessor |

Aturan:

1. `filelist` dan `files` boleh dipakai bersamaan; hasilnya digabung.
2. File `.f` boleh berisi `+incdir+`, `+define+`, dan komentar `#`.
3. Path relatif terhadap lokasi file konfigurasi.
4. Bila `filelist` menunjuk file yang tidak ada → error jelas, bukan diam.

## Ukuran dan base RAM

`[memory] ram`/`rom` menerima string ukuran:

| Bentuk | Contoh | Arti |
| --- | --- | --- |
| Byte | `"1024"` | 1024 byte |
| Hex | `"0x10000000"` | 256 MiB |
| Biner | `"4MiB"`, `"64M"`, `"2G"` | 4 MiB, 64 MiB, 2 GiB |

Bila `[memory].base` tidak diisi, base RAM mengikuti arsitektur:

| Arsitektur | Base default |
| --- | --- |
| `riscv32` / `riscv64` | `0x80000000` |
| `aarch64` / `arm64` / `arm32` | `0x40000000` |
| `x86_64` / lainnya | `0x0` |

Base eksplisit selalu menang: `[memory].base` → `[ram].base` → default
arsitektur.

## Status implementasi

| Bagian | Status |
| --- | --- |
| Section `[machine]`, `[execution]`, `[cpu]`, `[memory]`, `[firmware]`, `[interrupt]`, `[storage]`, `[network]`, `[display]`, `[observability]`, `[rtl]` | ✅ diparse (`mivon-emu::config`) |
| `parse_size` (`"4MiB"`, `"0x..."`) | ✅ |
| Resolusi legacy + section + base default per arsitektur | ✅ |
| Presedensi environment (`MIVON_ENGINE`, `MIVON_EXEC_MODE`, `MIVON_ARCH`, `MIVON_MACHINE`, `MIVON_DETERMINISTIC`) | ✅ |
| E2E config → region RAM runtime | ✅ `tests/emu_config_cli.rs` |
| `[rtl].filelist` otomatis masuk pipeline compile | ⏳ (baru diparse; wiring menyusul) |
| Section `[interrupt]/[storage]/[network]/[display]` memengaruhi machine | ⏳ (baru diparse) |


Contoh `rtl/soc.f`:

```
# SoC top
+incdir+rtl/include
+define+SYNTHESIS
rtl/alu.sv
rtl/regfile.sv
rtl/uart.sv
rtl/soc_top.sv
```

## Skema yang sudah ada (kompatibel)

Konfigurasi `.meu` saat ini mendukung subset:

```toml
top = "emu_soc"
mode = "hybrid"          # rtl | sim | emu | hybrid | coemu
accuracy = "functional"  # functional | cycle-accurate
cpu = "riscv32"
console = "pty"
block = ["rootfs.img"]
iso = "debian-riscv64.iso"
firmware = "opensbi.bin"
dtb = "board.dts"
seed = 12345

[ram]
base = 0x80000000
size = 0x40000000

[[devices]]
name = "u_uart"
rtl = "uart.sv"
mmio = 0x10000000
size = 0x1000
irq = 5
```

Skema baru memperluas ini tanpa memutus file lama: field yang tidak dikenal
diabaikan dengan peringatan, bukan error fatal.

## Environment variables

Namespace konsisten; jangan mencampur control flag dengan konfigurasi guest OS.

| Variable | Fungsi |
| --- | --- |
| `MIVON_ENGINE` | Execution engine |
| `MIVON_EXEC_MODE` | functional / cycle / timing / debug |
| `MIVON_ARCH` | Arsitektur |
| `MIVON_MACHINE` | Machine profile |
| `MIVON_RTL_CACHE` | RTL compilation cache |
| `MIVON_RTL_PARALLEL` | Parallel RTL evaluation |
| `MIVON_RTL_THREADS` | Scheduler threads |
| `MIVON_RTL_OPT_LEVEL` | RTL optimization |
| `MIVON_DETERMINISTIC` | Deterministic execution |
| `MIVON_SIM_TIME_LIMIT` | Simulation time limit |
| `MIVON_MAX_CYCLES` | Maximum clock cycles |
| `MIVON_MEMORY_LIMIT` | Memory limit |
| `MIVON_TRACE` | Trace control |
| `MIVON_TRACE_FORMAT` | Trace format |
| `MIVON_WAVEFORM` | Waveform generation |
| `MIVON_PROFILING` | Profiling |
| `MIVON_SNAPSHOT_INTERVAL` | Checkpoint interval |
| `MIVON_DEBUG` | Debug mode |
| `MIVON_LOG_LEVEL` | Logging |
| `MIVON_LOG_FORMAT` | Logging format |

Contoh:

```shell
MIVON_ENGINE=rtl \
MIVON_EXEC_MODE=cycle \
MIVON_RTL_PARALLEL=1 \
MIVON_DETERMINISTIC=1 \
MIVON_TRACE=1 \
mivon machine start android-arm64
```

## Prioritas konfigurasi

Urutan dari **paling kuat** ke paling lemah:

```
CLI flag  >  environment variable  >  file TOML  >  machine profile  >  default
```

Aturan:

1. CLI selalu menang untuk satu nilai yang sama.
2. Environment variable menimpa TOML tetapi tidak menimpa CLI.
3. Machine profile menyediakan default; TOML menimpanya.
4. Default bawaan harus aman dan terdokumentasi.

## Validasi

- Nilai ukuran (`"4096MiB"`, `"0x10000000"`) harus bisa diparse; error jelas
  bila tidak.
- Region memori tidak boleh overlap.
- Device yang dirujuk profile tetapi tidak ada di `[rtl]` → error saat build
  machine, bukan hang saat boot.
- `deterministic = true` menonaktifkan sumber non-determinisme (waktu host,
  RNG tanpa seed) dan mencatat I/O host untuk replay.
