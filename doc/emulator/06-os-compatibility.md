# 06 — OS Compatibility Architecture

Mivon **tidak** membuat implementasi khusus untuk setiap distribusi Linux atau
setiap versi Windows. Yang dipakai adalah **Machine Profile + Guest
Compatibility Contract**.

## Machine profile

| Machine profile | Guest OS |
| --- | --- |
| `mivon-rv64` | Linux, BSD, custom OS |
| `mivon-arm64` | Android, Linux, BSD |
| `mivon-x64` | Windows, Linux, BSD |
| `mivon-arm32` | Embedded Linux, Android legacy |

Profile adalah **konfigurasi deklaratif** dari sebuah komputer virtual. Selama
sebuah OS kompatibel dengan profile tersebut, pengguna tidak perlu mengubah RTL
setiap kali mencoba distribusi berbeda.

## Isi sebuah profile

Setiap profile mendefinisikan:

- ISA.
- CPU implementation (RTL/model).
- RAM layout.
- Device topology.
- Interrupt topology.
- Firmware.
- Boot interface.
- Device compatibility.
- Supported execution modes.

Profile tidak mendefinisikan perilaku OS. Ia hanya mendefinisikan hardware yang
dilihat OS.

## Guest Compatibility Contract

Kontrak ini menjawab: **kapan sebuah OS boleh dinyatakan "didukung" pada
profile tertentu?**

| Dimensi | Pertanyaan | Bukti yang diterima |
| --- | --- | --- |
| Boot | Sampai mana boot berjalan? | Log boot sampai milestone tertentu |
| Kernel | Apakah kernel menyelesaikan init? | Marker kernel + `init` berjalan |
| Driver | Apakah driver menemukan device? | Probe sukses tanpa error fatal |
| Userspace | Apakah init system berjalan? | Shell/service aktif |
| Storage | Apakah root filesystem terbaca? | Mount + baca/tulis |
| Network | Apakah interface muncul? | `ip link`, DHCP opsional |
| Display | Apakah output tampil? | Frame/text muncul |
| Stability | Apakah bertahan N menit? | Uji durasi tanpa panic |

Status kompatibilitas **tidak boleh** berupa klaim biner "support/tidak". Ia
harus berupa matriks dengan tingkat pencapaian.

## Contoh matriks (target, bukan hasil)

| Guest | Profile | Boot | Userspace | Display | Catatan |
| --- | --- | --- | --- | --- | --- |
| Linux minimal | `mivon-rv64` | ⏳ | ⏳ | n/a | Target Phase 1 |
| Linux minimal | `mivon-arm64` | ⏳ | ⏳ | n/a | Target Phase 2 |
| AOSP ARM64 | `mivon-arm64` | ⏳ | ⏳ | ⏳ | Target Phase 3 |
| Linux distro | `mivon-x64` | ⏳ | ⏳ | ⏳ | Butuh x86-64 penuh |
| Windows | `mivon-x64` | ⏳ | ⏳ | ⏳ | Butuh UEFI/ACPI/APIC |
| BSD | `mivon-rv64` / `mivon-x64` | ⏳ | ⏳ | ⏳ | Setelah Linux stabil |

## "Semua OS" adalah target, bukan klaim

Istilah "menjalankan semua OS" adalah **target kompatibilitas jangka panjang**.
Sistem operasi dengan persyaratan firmware, CPU, atau perangkat khusus
membutuhkan machine profile yang sesuai. Contoh:

- Windows modern membutuhkan UEFI, ACPI, APIC, dan x86-64 penuh.
- Android membutuhkan ARM64 + GIC + PSCI + Device Tree.
- OS embedded bisa jadi hanya butuh CPU + RAM + UART.

Bila profile tidak menyediakan yang dibutuhkan OS, hasil yang benar adalah
**error yang jelas saat boot**, bukan hang tanpa pesan.

## Aturan kompatibilitas

1. **Satu OS, banyak profile bila perlu.** Jangan memaksa satu profile universal.
2. **Firmware adalah bagian profile.** UEFI/OpenSBI/DT bukan detail internal.
3. **Device discovery standar.** Guest memakai mekanisme platform (DT/ACPI/PCI),
   bukan API internal Mivon.
4. **Batasan didokumentasikan.** Setiap profile mencantumkan device yang ada dan
   yang tidak ada.
5. **Regresi diuji.** Setiap profile punya smoke test boot yang dijalankan di
   CI/regression ([11-validation-roadmap.md](11-validation-roadmap.md)).

## Hubungan dengan konfigurasi

Machine profile adalah **preset** di atas skema TOML
([08-configuration.md](08-configuration.md)). Pengguna boleh menimpa sebagian
field, tetapi profile menyediakan default yang konsisten dan sudah diuji.
