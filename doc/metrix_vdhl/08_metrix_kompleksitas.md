# Metrix VHDL — Kompleksitas & Kualitas Desain

Referensi standar: IEEE 1076, McCabe Cyclomatic Complexity, maintainability metrics.

## 1. Kompleksitas Sikloid (Cyclomatic Complexity)
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `cc_proses_total` | Jumlah total kompleksitas sikmoid di semua process | Teridentifikasi |
| `cc_proses_maks` | Kompleksitas sikmoid tertinggi pada satu process | Teridentifikasi |
| `cc_proses_rata_rata` | Rata-rata kompleksitas sikmoid per process | Teridentifikasi |
| `cc_if_total` | Jumlah total `if` yang berkontribusi pada CC | Teridentifikasi |
| `cc_case_total` | Jumlah total `case` yang berkontribusi pada CC | Teridentifikasi |
| `cc_loop_total` | Jumlah total `loop` yang berkontribusi pada CC | Teridentifikasi |
| `cc_wait_total` | Jumlah total `wait` yang berkontribusi pada CC | Teridentifikasi |

## 2. Nesting Depth
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `nesting_proses_maks` | Kedalaman bersarang maksimum dalam process | Teridentifikasi |
| `nesting_if_maks` | Kedalaman bersarang `if` maksimum | Teridentifikasi |
| `nesting_case_maks` | Kedalaman bersarang `case` maksimum | Teridentifikasi |
| `nesting_loop_maks` | Kedalaman bersarang `loop` maksimum | Teridentifikasi |
| `nesting_blok_maks` | Kedalaman bersarang `block` maksimum | Teridentifikasi |
| `nesting_generate_maks` | Kedalaman bersarang `generate` maksimum | Teridentifikasi |

## 3. Ukuran Unit Desain
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `entity_baris_maks` | Jumlah baris maksimum dalam satu entity | Teridentifikasi |
| `architecture_baris_maks` | Jumlah baris maksimum dalam satu architecture | Teridentifikasi |
| `proses_baris_maks` | Jumlah baris maksimum dalam satu process | Teridentifikasi |
| `package_baris_maks` | Jumlah baris maksimum dalam satu package | Teridentifikasi |
| `file_baris_maks` | Jumlah baris maksimum dalam satu file | Teridentifikasi |

## 4. Hubungan Antara Unit (Coupling)
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `coupling_entity_total` | Jumlah total hubungan antar entity | Teridentifikasi |
| `coupling_komponen_total` | Jumlah total hubungan antar komponen | Teridentifikasi |
| `instantiasi_cross_entity` | Jumlah instansi komponen yang melewati boundary entity | Teridentifikasi |
| `package_dependensi_total` | Jumlah total dependensi antar package | Teridentifikasi |

## 5. Cohesi (Cohesion)
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `proses_satu_tanggung_jawab` | Jumlah process dengan satu tanggung jawab (tinggi) | Teridentifikasi |
| `proses_banyak_tanggung_jawab` | Jumlah process dengan banyak tanggung jawab (rendah) | Teridentifikasi |
| `sinyal_lokal_total` | Jumlah sinyal yang hanya digunakan dalam satu unit | Teridentifikasi |
| `sinyal_global_total` | Jumlah sinyal yang digunakan di banyak unit | Teridentifikasi |

## 6. Dead Code & Unused
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `sinyal_tidak_dipakai` | Jumlah sinyal yang dideklarasikan tidak pernah digunakan | Teridentifikasi |
| `variabel_tidak_dipakai` | Jumlah variabel yang dideklarasikan tidak pernah digunakan | Teridentifikasi |
| `konstanta_tidak_dipakai` | Jumlah konstanta yang dideklarasikan tidak pernah digunakan | Teridentifikasi |
| `komponen_tidak_dipakai` | Jumlah komponen yang dideklarasikan tidak pernah diinstansiasi | Teridentifikasi |
| `proses_tidak_dipakai` | Jumlah process yang tidak memiliki penetapan atau pemanggilan | Teridentifikasi |
| `generate_tidak_dipakai` | Jumlah generate yang tidak menghasilkan instansi | Teridentifikasi |

## 7. Maintainability Index
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `mi_entity` | Indeks kemudahan pemeliharaan per entity | Teridentifikasi |
| `mi_architecture` | Indeks kemudahan pemeliharaan per architecture | Teridentifikasi |
| `mi_file` | Indeks kemudahan pemeliharaan per file | Teridentifikasi |
| `mi_kategori` | Kategori mi (tinggi/sedang/rendah) | Teridentifikasi |

## 8. Portabilitas & Sintesis
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `konstruksi_non_sintesis_total` | Jumlah konstruksi yang tidak dapatdisintesis (wait, file I/O, dll.) | Teridentifikasi |
| `konstruksi_sintesis_total` | Jumlah konstruksi yang dapatdisintesis | Teridentifikasi |
| `rasio_sintesis` | Rasio konstruksi sintesis terhadap total | Teridentifikasi |
| `dependensi_library_spesifik` | Jumlah dependensi pada library spesifik vendor | Teridentifikasi |

## 9. Status Implementasi Mivon
- [x] Perhitungan kompleksitas sikmoid (CC) per process (via if/case/loop counting)
- [x] Deteksi kedalaman bersarang (nesting depth) untuk semua struktur kontrol
- [x] Pengukuran ukuran unit desain (baris per entity/architecture/proses)
- [x] Deteksi coupling antara entity dan komponen (via component instantiation)
- [x] Deteksi dead code (sinyal, variabel, konstanta, komponen tidak dipakai)
- [x] Perhitungan maintainability index (estimasi dari ukuran dan kompleksitas)
- [x] Deteksi konstruksi non-sintesis (wait, file I/O, dll.)
- [x] Semua metrik dihitung secara statis (tanpa simulasi)

---
## Implementasi Stage 1-3 (Selesai)
- Nesting depth tracking untuk if/case/loop/process/generate
- Component instantiation coupling detection
- Signal/variable/constant usage tracking untuk dead code detection
- Non-sintesis construct detection (wait, generate)
- Static metrik extraction (tanpa simulasi)

File: `doc/metrix_vdhl/08_metrix_kompleksitas.md`
Versi: 1.1
Standar: IEEE 1076, McCabe CC