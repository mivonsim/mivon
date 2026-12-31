# 09 — CLI Redesign

CLI baru berorientasi **machine lifecycle**, bukan sekadar menjalankan file
emulator.

## Perintah

| Command | Fungsi |
| --- | --- |
| `mivon machine create` | Membuat virtual machine |
| `mivon machine list` | Melihat seluruh VM |
| `mivon machine inspect` | Memeriksa konfigurasi |
| `mivon machine start` | Menjalankan VM |
| `mivon machine stop` | Menghentikan VM |
| `mivon machine reset` | Reset sistem |
| `mivon machine snapshot` | Mengambil snapshot |
| `mivon machine restore` | Memulihkan snapshot |
| `mivon machine clone` | Menggandakan VM |
| `mivon machine export` | Mengekspor machine |
| `mivon machine import` | Mengimpor machine |
| `mivon rtl inspect` | Memeriksa RTL platform |
| `mivon rtl validate` | Validasi RTL |
| `mivon trace record` | Merekam eksekusi |
| `mivon trace replay` | Memutar ulang trace |
| `mivon debug attach` | Menghubungkan debugger |
| `mivon benchmark run` | Menjalankan benchmark |

## Contoh penggunaan

```shell
mivon machine create android-arm64 \
    --arch aarch64 \
    --profile android

mivon machine start android-arm64

mivon machine inspect android-arm64

mivon trace record android-arm64 \
    --output android.trace
```

## Struktur state machine

Satu VM disimpan sebagai direktori:

```
machines/android-arm64/
├── machine.toml      # konfigurasi (lihat 08-configuration.md)
├── state.json        # status lifecycle
├── snapshots/        # snapshot bernama
├── traces/           # trace hasil record
└── logs/
```

`machine create` menulis `machine.toml` + `state.json`; `machine start`
membaca keduanya. State tidak boleh disimpan di lokasi tersembunyi di luar
direktori machine.

## Lifecycle

```
created → stopped → running → stopped
              ↑         │
              └─ reset ─┘
running → snapshot → running
stopped → restore → running
```

Aturan:

- `start` pada machine yang sudah `running` → error jelas (bukan dua proses).
- `stop` harus idempoten.
- `reset` mengembalikan state hardware, bukan menghapus konfigurasi.
- `snapshot`/`restore` memakai format deterministik yang sama dengan runtime
  ([10-observability.md](10-observability.md)).

## Kompatibilitas dengan `mivon emu`

CLI lama tetap tersedia selama masa transisi:

| Lama | Baru (target) |
| --- | --- |
| `mivon emu file.sv --dump-mhir` | `mivon rtl inspect file.sv` |
| `mivon emu --run --load-elf prog.elf` | `mivon machine start <vm>` |
| `mivon emu --boot-iso x.iso` | `mivon machine start <vm>` dengan storage ISO |
| `mivon emu --snapshot-save f` | `mivon machine snapshot <vm> --output f` |
| `mivon emu --serial` | `mivon machine start <vm> --console serial` |

`mivon emu` tidak dihapus mendadak: ia menjadi jalur low-level untuk debug RTL
dan bring-up, sementara `mivon machine` menjadi jalur utama pengguna.

## Exit code

| Kode | Arti |
| --- | --- |
| 0 | Sukses |
| 1 | Error umum (config, IO) |
| 2 | Error argumen |
| 10 | Machine tidak ditemukan |
| 11 | Pelanggaran aturan protokol/device |
| 12 | Boot gagal pada milestone yang diminta |
| 13 | Snapshot/trace tidak kompatibel |

Exit code harus stabil agar bisa dipakai script/CI.

## Prinsip

1. **Satu perintah, satu niat.** Jangan menumpuk banyak aksi dalam satu flag.
2. **Output bisa dibaca mesin.** `--json` untuk `list`/`inspect`/`status`.
3. **Error actionable.** Sebut file, field, dan nilai yang salah.
4. **Tidak ada state tersembunyi.** Semua state VM ada di direktorinya.
5. **Deterministik.** Perintah yang sama pada konfigurasi sama menghasilkan
   perilaku sama.

## Status implementasi

Crate: `crates/mivon-machine` (Virtualization Manager slice pertama).

| Perintah | Status |
| --- | --- |
| `vm` (emulasi langsung) `[--targets] [--run] [--load-elf] [--boot-iso] [...]` | ✅ |
| `vm create <name> [--arch] [--profile] [--config]` | ✅ |
| `vm list [--json]` | ✅ |
| `vm inspect <name> [--json]` | ✅ |
| `vm start <name> [--load-elf] [--boot-iso] [--max-steps] [--serial] [--record-transactions]` | ✅ (RV32 ELF, x86 ISO; riscv64 El Torito deteksi boot image, gap FAT ESP dicatat) |
| `vm stop <name>` / `vm reset <name>` | ✅ (status lifecycle) |
| `vm snapshot <name> [--output] [--at-steps N]` | ✅ (`MIVSNAP1`) |
| `vm restore <name> --input <path>` | ✅ |
| `vm clone/export/import` | ✅ |
| `rtl inspect/validate` | ✅ |
| `trace record/replay` | ✅ |
| `debug attach` | ✅ |
| `benchmark run` | ✅ |
| `transaction analyze <file>` | ✅ |
| `vm --structured-trace <file>` | ✅ (event-based trace JSON) |

Root direktori: `--root DIR` > `MIVON_MACHINES_DIR` > `./machines`.

`machine create` menulis `machine.toml` + `state.json` secara atomik. Bila
`--config` dipakai, file disalin apa adanya (tidak boleh digabung
`--arch`/`--profile`). Nama machine divalidasi: ASCII alfanumerik, `-`, `_`,
`.`, maksimal 64 karakter, tidak diawali titik.

`machine start` berjalan **foreground**: status menjadi `running` selama run,
lalu `stopped` setelah selesai atau gagal. Media boot saat ini:

- `--load-elf <elf>` — interpreter RV32 sampai `ebreak`/trap.
- `--boot-iso <iso>` — x86 real-mode El Torito; riscv64 diekstrak boot image via El Torito, deteksi PE32+ vs FAT16 ESP (gap Fase 2 dicatat, exit 0). (atau `iso = "..."` di TOML).

`vm stop` bersifat idempoten dan menandai status `stopped`; ia belum
menghentikan proses background (start masih foreground). `vm reset`
mengembalikan status ke `stopped` tanpa mengubah konfigurasi.

`vm snapshot` menjalankan machine sampai `--at-steps` lalu menyimpan
checkpoint `MIVSNAP1` (CPU + memori sparse + counter). Default output:
`<machine>/snapshots/snapshot.mivsnap`. `vm restore` memuat checkpoint,
memvalidasi memory map (nama/base/size harus sama), lalu melanjutkan eksekusi;
`--load-elf`/`--boot-iso` harus sama dengan saat snapshot dibuat.
`vm start` juga menerima `--snapshot-load`/`--snapshot-save` untuk alur
yang sama tanpa perintah terpisah.

E2E: `tests/machine_cli.rs` (create → list JSON → inspect JSON, duplikat,
nama tidak valid, machine hilang, `--config`, start ELF RV32, start tanpa
media, stop/reset idempoten, snapshot → restore → lanjut sampai ebreak).

## `mivon rtl`

| Perintah | Fungsi |
| --- | --- |
| `rtl inspect <target> [--top] [--memory-map]` | Dump MHIR / memory map (jalur yang sama dengan `vm --dump-mhir`) |
| `rtl validate <target> [--top] [--json]` | Parse + elaborate saja; laporan `valid/top/modules` |

Keduanya menerima `-I`/`-D` dan target file/direktori/file list. E2E:
`tests/rtl_cli.rs` (MHIR tampil, mode memory-map saja, validate JSON,
RTL invalid → exit non-nol).
