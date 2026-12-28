# Metrix VHDL — Instansi Komponen & Generate

Referensi standar: IEEE 1076 (Component Instantiation, Generate Statement, Block).

## 1. Component Declaration
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `komponen_total` | Jumlah total deklarasi `component` | Teridentifikasi |
| `komponen_dengan_port` | Jumlah component yang memiliki klausa `port` | Teridentifikasi |
| `komponen_port_total` | Jumlah total port di semua component | Teridentifikasi |

## 2. Component Instantiation
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `instansi_total` | Jumlah total instansi komponen (`label : komponen port map (...)`) | Teridentifikasi |
| `instansi_berlabel` | Jumlah instansi yang memiliki label | Teridentifikasi |
| `instansi_port_map_total` | Jumlah total asosiasi port map di semua instansi | Teridentifikasi |
| `instansi_nama_komponen_unik` | Jumlah nama komponen unik yang diinstansiasi | Teridentifikasi |
| `instansi_komponen_tidak_diketahui` | Jumlah instansi yang merujuk komponen yang tidak dideklarasikan | Harus 0 |

## 3. Port Map Association
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `port_map_nama` | Jumlah asosiasi port map dengan nama formal (`nama => ekspresi`) | Teridentifikasi |
| `port_map_posisional` | Jumlah asosiasi port map posisi (tanpa nama) | Teridentifikasi |
| `port_map_open` | Jumlah asosiasi port map yang menggunakan `open` | Teridentifikasi |

## 4. Generate Statement
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `generate_total` | Jumlah total pernyataan `generate` | Teridentifikasi |
| `generate_for` | Jumlah generate dengan rentang `for` | Teridentifikasi |
| `generate_if` | Jumlah generate dengan kondisi `if` | Teridentifikasi |
| `generate_berlabel` | Jumlah generate yang memiliki label | Teridentifikasi |
| `generate_bersarang` | Jumlah generate yang bersarang | Teridentifikasi |
| `generate_unterminated` | Jumlah generate yang tidak ditutup `end generate` | Harus 0 |

## 5. Block Statement
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `blok_total` | Jumlah total blok (`label : block (...) is ... end block`) | Teridentifikasi |
| `blok_berlabel` | Jumlah blok yang memiliki label | Teridentifikasi |
| `blok_bersarang` | Jumlah blok yang bersarang | Teridentifikasi |
| `blok_unterminated` | Jumlah blok yang tidak ditutup `end block` | Harus 0 |

## 6. Fan-in / Fan-out (Komponen)
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `fan_in_maks` | Jumlah maksimum instansi yang menyambung ke satu sinyal | Teridentifikasi |
| `fan_out_maks` | Jumlah maksimum instansi yang dikontrol oleh satu sinyal | Teridentifikasi |
| `komponen_dipakai_total` | Jumlah komponen yang paling sedikit diinstansikan satu kali | Teridentifikasi |
| `komponen_tidak_dipakai` | Jumlah komponen yang dideklarasikan tetapi tidak pernah diinstansikan | Teridentifikasi |

## 7. Hierarki Desain
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `level_hierarki_maks` | Kedalaman maksimum hierarki instansi komponen | Teridentifikasi |
| `pohon_instansi_total` | Jumlah total node dalam pohon instansi | Teridentifikasi |
| `daun_instansi_total` | Jumlah instansi tanpa instansi anak (daun) | Teridentifikasi |

## 8. Status Implementasi Mivon
- [x] Semua deklarasi `component` diidentifikasi dengan nama dan port
- [x] Semua instansi komponen diidentifikasi dengan label, nama komponen, dan port map
- [x] Deteksi asosiasi port map (nama/posisional/open)
- [x] Semua pernyataan `generate` dan `block` diidentifikasi
- [x] Deteksi komponen yang direferensi tetapi tidak dideklarasikan
- [x] Deteksi pernyataan yang tidak ditutup (`unterminated`)
- [x] 1-based line tracking untuk semua instansi dan generate

---
## Implementasi Stage 1-3 (Selesai)
- Component declaration dan instantiation parsing
- Generic map dan port map dengan asosiasi nama
- Generate statement dengan `for` dan `if` scheme
- IR output: component count, instance count, generate count
- Test bench: counter_tb.vhd dengan component instantiation dan generate

File: `doc/metrix_vdhl/05_metrix_instansi.md`
Versi: 1.1
Standar: IEEE 1076