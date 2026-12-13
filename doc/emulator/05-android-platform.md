# 05 — Mivon Android Platform (MAP)

Android perlu menjadi **platform tersendiri** di Mivon, bukan sekadar template
VM Linux. Target utama: **ARM64**.

Nama subsystem: **Mivon Android Platform (MAP)**.

## Posisi MAP

MAP adalah lapisan integrasi di atas machine ARM64 — bukan implementasi Android
itu sendiri. Isinya:

- Profil machine ARM64 untuk Android.
- Konfigurasi boot.
- Pemeriksaan kompatibilitas.
- Tooling (image, packaging, trace).
- Dokumentasi batasan.

Implementasi kernel, ART, Bionic, HAL, dan framework tetap milik AOSP; MAP
menyediakan **hardware virtual** dan jalur boot yang benar.

## Boot architecture

```
MIVON HOST
    │
    ▼
MIVON VIRTUALIZATION MANAGER
    │
    ▼
AARCH64 RTL MACHINE
    │
    ├── CPU / MMU
    ├── GIC / Timer
    ├── RAM
    ├── Storage
    ├── Network
    └── Display
    │
    ▼
BOOT ROM / FIRMWARE
    │
    ▼
ANDROID BOOTLOADER
    │
    ▼
LINUX KERNEL
    │
    ▼
ANDROID INIT
    │
    ├── SELinux
    ├── Binder
    ├── HAL
    ├── System Services
    └── ART
    │
    ▼
ANDROID FRAMEWORK
    │
    ▼
ANDROID APPLICATIONS
```

## Compatibility layers

| Layer | Komponen | Target |
| --- | --- | --- |
| Boot | Firmware, bootloader | Boot Android |
| Kernel | ARM64 Linux kernel | Kernel compatibility |
| Hardware | Device Tree, drivers | Device compatibility |
| Graphics | DRM/KMS, GPU interface | Rendering |
| Android HAL | Hardware abstraction | System services |
| Runtime | ART, Bionic | Application execution |
| Security | SELinux, Binder security | Android security model |
| Services | Android framework | App compatibility |

Setiap layer punya definisi "berhasil" sendiri. Jangan mencampur "kernel boot"
dengan "aplikasi berjalan".

## Tahapan kompatibilitas

| Tahap | Bukti | Status |
| --- | --- | --- |
| T0 — Machine hidup | ARM64 machine + RAM + console | ⏳ |
| T1 — Firmware/bootloader | Boot chain berjalan sampai kernel entry | ⏳ |
| T2 — Kernel boot | Kernel ARM64 mencapai `init` | ⏳ |
| T3 — Userspace awal | `init` + system services dasar | ⏳ |
| T4 — Framework | Launcher tampil, app dasar jalan | ⏳ |
| T5 — Graphics | DRM/KMS + GPU virtual menghasilkan frame | ⏳ |
| T6 — GMS | Layanan Google | Di luar cakupan default |

## Prasyarat teknis ARM64

Untuk mencapai T0–T4, machine ARM64 membutuhkan:

- CPU ARMv8-A (RTL atau model yang memenuhi kontrak ISA).
- Exception levels (EL0–EL3) dan privilege model.
- MMU + virtual memory (4-level, 4 KB/2 MB/1 GB page).
- **GIC** (Generic Interrupt Controller) — v2 atau v3.
- **Generic Timer** (CNTP/CNTV).
- **PSCI** untuk power management dan CPU bring-up.
- Device Tree atau mekanisme discovery setara.
- Storage (virtio-blk atau setara) untuk system image.
- Network (virtio-net) untuk debugging/opsional.
- Display + input (touchscreen) untuk tahap framework.

## Device Tree dan ACPI

Android ARM64 umumnya memakai **Device Tree**. MAP harus bisa:

- Menyediakan DT yang cocok dengan machine profile.
- Memvalidasi bahwa node DT yang dirujuk driver benar-benar ada di machine.
- Menolak boot dengan pesan jelas bila device wajib tidak tersedia, alih-alih
  menggantung tanpa output.

## Batasan yang harus dinyatakan terbuka

1. **AOSP dulu.** Target validasi awal adalah AOSP ARM64. Distribusi Android
   lain menyusul setelah baseline stabil.
2. **GMS bukan bagian otomatis.** Google Mobile Services memerlukan lisensi dan
   persyaratan tersendiri; tidak tersedia hanya karena AOSP bisa boot.
3. **Vendor interface tidak dijamin.** Banyak image Android bergantung pada HAL
   vendor tertentu. MAP hanya menyediakan hardware virtual yang
   didokumentasikan.
4. **Performa belum dijanjikan.** Boot Android lewat RTL full-system bisa jauh
   lebih lambat dari emulator hardware-assisted. Angka harus diukur, bukan
   diasumsikan (lihat [11-validation-roadmap.md](11-validation-roadmap.md)).
5. **GPU.** Tanpa GPU RTL/virtual yang memadai, framework bisa boot tetapi
   rendering mungkin software-only.

## Milestone

> **Milestone Phase 3:** Android AOSP ARM64 berhasil boot sampai launcher dan
> menjalankan aplikasi dasar pada machine `mivon-arm64`.

Sampai milestone itu tercapai, status Android adalah **⏳ desain**, bukan
fitur yang sudah ada.
