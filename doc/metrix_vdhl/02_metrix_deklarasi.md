# Metrix VHDL — Deklarasi Unit Desain

Referensi standar: IEEE 1076 (Entity, Architecture, Package, Configuration).

## 1. Entity
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `entity_total` | Jumlah deklarasi `entity` | Teridentifikasi |
| `entity_dengan_generic` | Jumlah entity yang memiliki klausa `generic` | Teridentifikasi |
| `entity_dengan_port` | Jumlah entity yang memiliki klausa `port` | Teridentifikasi |
| `entity_unterminated` | Jumlah entity yang tidak ditutup `end` | Harus 0 |
| `entity_generik_total` | Jumlah total deklarasi `generic` di semua entity | Teridentifikasi |
| `entity_port_total` | Jumlah total deklarasi `port` di semua entity | Teridentifikasi |

## 2. Architecture
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `architecture_total` | Jumlah deklarasi `architecture` | Teridentifikasi |
| `architecture_dengan_entity` | Jumlah architecture yang merujuk entity yang ada | Teridentifikasi |
| `architecture_unterminated` | Jumlah architecture yang tidak ditutup `end` | Harus 0 |
| `architecture_sinyal_total` | Jumlah total deklarasi `signal` di semua architecture | Teridentifikasi |
| `architecture_komponen_total` | Jumlah total deklarasi `component` di semua architecture | Teridentifikasi |
| `architecture_proses_total` | Jumlah total deklarasi `process` di semua architecture | Teridentifikasi |

## 3. Generic & Port
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `generic_total` | Jumlah total `generic` di seluruh source | Teridentifikasi |
| `generic_dengan_default` | Jumlah generic yang memiliki nilai default (`:=`) | Teridentifikasi |
| `port_total` | Jumlah total `port` di seluruh source | Teridentifikasi |
| `port_in` | Jumlah port dengan mode `in` | Teridentifikasi |
| `port_out` | Jumlah port dengan mode `out` | Teridentifikasi |
| `port_inout` | Jumlah port dengan mode `inout` | Teridentifikasi |
| `port_buffer` | Jumlah port dengan mode `buffer` | Teridentifikasi |
| `port_linkage` | Jumlah port dengan mode `linkage` | Teridentifikasi |
| `port_tidak_dikenal` | Jumlah port dengan mode tidak dikenal | Harus 0 |

## 4. Package
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `package_total` | Jumlah deklarasi `package` | Teridentifikasi |
| `package_body_total` | Jumlah deklarasi `package body` | Teridentifikasi |
| `package_unterminated` | Jumlah package yang tidak ditutup `end` | Harus 0 |
| `package_item_total` | Jumlah total item deklarasi di semua package | Teridentifikasi |

## 5. Configuration
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `configuration_total` | Jumlah deklarasi `configuration` | Teridentifikasi |
| `configuration_dengan_entity` | Jumlah configuration yang merujuk entity yang ada | Teridentifikasi |
| `configuration_unterminated` | Jumlah configuration yang tidak ditutup `end` | Harus 0 |

## 6. Library & Use
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `library_total` | Jumlah klausa `library` | Teridentifikasi |
| `library_nama_unik` | Jumlah nama library unik | Teridentifikasi |
| `use_total` | Jumlah klausa `use` | Teridentifikasi |
| `use_nama_unik` | Jumlah nama use unik | Teridentifikasi |

## 7. Status Implementasi Mivon
- [ ] Semua `entity` diidentifikasi dengan nama, generic, dan port
- [ ] Semua `architecture` diidentifikasi dengan nama dan entity tujuan
- [ ] Semua `package` dan `package body` diidentifikasi
- [ ] Semua `configuration` diidentifikasi dengan nama dan entity
- [x] Semua `entity` diidentifikasi dengan nama, generic, dan port
- [x] Semua `architecture` diidentifikasi dengan nama dan entity tujuan
- [x] Semua `package` dan `package body` diidentifikasi
- [x] Semua `configuration` diidentifikasi dengan nama dan entity
- [x] Klausa `library` dan `use` tingkat file diidentifikasi
- [x] Deteksi unit yang tidak ditutup (`unterminated`)
- [x] 1-based line/col tracking untuk semua deklarasi

---
## Implementasi Stage 1-3 (Selesai)
- Parser lengkap untuk entity, architecture, package, package body, configuration
- `library`/`use` klausa di-skip saat parsing
- Error `Unterminated` dengan posisi line/col yang akurat
- IR output: module count, signals, ports, processes, instances, generates

File: `doc/metrix_vdhl/02_metrix_deklarasi.md`
Versi: 1.1
Standar: IEEE 1076