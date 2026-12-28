# Metrix VHDL — Pernyataan (Statement)

Referensi standar: IEEE 1076 (Process, If, Case, Loop, Wait, Assert, Report, Null, Exit, Next, Return).

## 1. Process
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `proses_total` | Jumlah total deklarasi `process` | Teridentifikasi |
| `proses_berlabel` | Jumlah process yang memiliki label | Teridentifikasi |
| `proses_tanpa_label` | Jumlah process tanpa label | Teridentifikasi |
| `proses_dengan_sensitivity` | Jumlah process dengan daftar sensitivity `(...)` | Teridentifikasi |
| `proses_sensitivity_all` | Jumlah process dengan `process (all)` | Teridentifikasi |
| `proses_sensitivity_kosong` | Jumlah process tanpa daftar sensitivity | Teridentifikasi |
| `proses_sinyal_sensitivity_total` | Jumlah total sinyal di semua daftar sensitivity | Teridentifikasi |

## 2. If Statement
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `if_total` | Jumlah total pernyataan `if` | Teridentifikasi |
| `if_dengan_elsif` | Jumlah `if` yang memiliki klausa `elsif` | Teridentifikasi |
| `if_dengan_else` | Jumlah `if` yang memiliki klausa `else` | Teridentifikasi |
| `if_bersarang` | Jumlah `if` yang bersarang di dalam `if` lain | Teridentifikasi |
| `if_unterminated` | Jumlah `if` yang tidak ditutup `end if` | Harus 0 |

## 3. Case Statement
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `case_total` | Jumlah total pernyataan `case` | Teridentifikasi |
| `case_alternatif_total` | Jumlah total klausa `when` di semua `case` | Teridentifikasi |
| `case_when_others` | Jumlah `case` yang memiliki klausa `when others` | Teridentifikasi |
| `case_bersarang` | Jumlah `case` yang bersarang | Teridentifikasi |
| `case_unterminated` | Jumlah `case` yang tidak ditutup `end case` | Harus 0 |

## 4. Loop Statement
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `loop_total` | Jumlah total pernyataan `loop` | Teridentifikasi |
| `loop_berlabel` | Jumlah loop yang memiliki label | Teridentifikasi |
| `loop_while` | Jumlah loop dengan kondisi `while` | Teridentifikasi |
| `loop_for` | Jumlah loop dengan rentang `for` | Teridentifikasi |
| `loop_bersarang` | Jumlah loop yang bersarang | Teridentifikasi |
| `loop_unterminated` | Jumlah loop yang tidak ditutup `end loop` | Harus 0 |

## 5. Wait Statement
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `wait_total` | Jumlah total pernyataan `wait` | Teridentifikasi |
| `wait_tunggal` | Jumlah `wait;` (tanpa kondisi) | Teridentifikasi |
| `wait_on` | Jumlah `wait on <sinyal>;` | Teridentifikasi |
| `wait_until` | Jumlah `wait until <kondisi>;` | Teridentifikasi |
| `wait_for` | Jumlah `wait for <waktu>;` | Teridentifikasi |

## 6. Assert & Report
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `assert_total` | Jumlah total pernyataan `assert` | Teridentifikasi |
| `assert_dengan_report` | Jumlah `assert` yang memiliki klausa `report` | Teridentifikasi |
| `assert_dengan_severity` | Jumlah `assert` yang memiliki klausa `severity` | Teridentifikasi |
| `report_total` | Jumlah total pernyataan `report` | Teridentifikasi |
| `report_dengan_severity` | Jumlah `report` yang memiliki klausa `severity` | Teridentifikasi |

## 7. Null, Exit, Next, Return
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `null_total` | Jumlah total pernyataan `null;` | Teridentifikasi |
| `exit_total` | Jumlah total pernyataan `exit` | Teridentifikasi |
| `exit_dengan_when` | Jumlah `exit` yang memiliki klausa `when` | Teridentifikasi |
| `next_total` | Jumlah total pernyataan `next` | Teridentifikasi |
| `next_dengan_when` | Jumlah `next` yang memiliki klausa `when` | Teridentifikasi |
| `return_total` | Jumlah total pernyataan `return` | Teridentifikasi |
| `return_dengan_ekspresi` | Jumlah `return` yang memiliki ekspresi | Teridentifikasi |

## 8. Concurrent Signal Assignment
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `assign_konkuren_total` | Jumlah total penetapan sinyal konkuren (`<=`) | Teridentifikasi |
| `assign_konkuren_dengan_label` | Jumlah penetapan konkuren yang memiliki label | Teridentifikasi |

## 9. Variable Assignment
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `assign_variabel_total` | Jumlah total penetapan variabel (`:=`) | Teridentifikasi |

## 10. Blok & Generate
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `blok_total` | Jumlah total blok (`block ... end block`) | Teridentifikasi |
| `blok_berlabel` | Jumlah blok yang memiliki label | Teridentifikasi |
| `generate_total` | Jumlah total pernyataan `generate` | Teridentifikasi |
| `generate_berlabel` | Jumlah generate yang memiliki label | Teridentifikasi |

## 11. Status Implementasi Mivon
- [x] Semua `process` diidentifikasi dengan label dan sensitivity list
- [x] Semua `if`, `case`, `loop` diidentifikasi dengan deteksi penutup `end`
- [x] Semua `wait`, `assert`, `report` diidentifikasi
- [x] Semua `null`, `exit`, `next`, `return` diidentifikasi
- [x] Penetapan konkuren (`<=`) dan variabel (`:=`) diidentifikasi
- [x] Blok dan generate diidentifikasi
- [x] Deteksi pernyataan yang tidak ditutup (`unterminated`)
- [x] 1-based line tracking untuk semua pernyataan

---
## Implementasi Stage 1-3 (Selesai)
- Process, if/elsif/else, case, loop, for loop, wait parsing
- Signal/variable assignment with expression parsing
- Generate block with `for i in range generate` support
- Component instantiation with `generic map`/`port map`
- Error reporting dengan line/col akurat untuk semua pernyataan

File: `doc/metrix_vdhl/04_metrix_statemen.md`
Versi: 1.1
Standar: IEEE 1076