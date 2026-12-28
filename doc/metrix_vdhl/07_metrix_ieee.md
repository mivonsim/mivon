# Metrix VHDL — Pustaka IEEE & Standar Dukungan

Referensi standar: IEEE 1164 (std_logic_1164), IEEE 1076.2 (numeric_std), IEEE 1076.3 (synth), IEEE 1076.6 (VITAL), IEEE 1800 (PSL/SVA), IEC 62613 (SV-UVM cosim).

## 1. Pustaka IEEE yang Dipergunakan
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `ieee_std_logic_1164` | Apakah pustaka `ieee.std_logic_1164` digunakan | true/false |
| `ieee_numeric_std` | Apakah pustaka `ieee.numeric_std` digunakan | true/false |
| `ieee_math_real` | Apakah pustaka `ieee.math_real` digunakan | true/false |
| `std_textio` | Apakah pustaka `std.textio` digunakan | true/false |
| `ieee_float_pkg` | Apakah pustaka `ieee.float_pkg` digunakan | true/false |
| `ieee_fixed_pkg` | Apakah pustaka `ieee.fixed_pkg` digunakan | true/false |
| `ieee_std_logic_arith` | Apakah pustaka `ieee.std_logic_arith` digunakan (deprecated) | true/false |
| `ieee_std_logic_unsigned` | Apakah pustaka `ieee.std_logic_unsigned` digunakan (deprecated) | true/false |
| `library_lain_total` | Jumlah library non-IEEE yang digunakan | Teridentifikasi |

## 2. Tipe IEEE 1164
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `std_logic_total` | Jumlah deklarasi atau penggunaan tipe `std_logic` | Teridentifikasi |
| `std_ulogic_total` | Jumlah deklarasi atau penggunaan tipe `std_ulogic` | Teridentifikasi |
| `std_logic_vector_total` | Jumlah deklarasi atau penggunaan `std_logic_vector` | Teridentifikasi |
| `std_ulogic_vector_total` | Jumlah deklarasi atau penggunaan `std_ulogic_vector` | Teridentifikasi |
| `std_logic_table_total` | Jumlah tabel resolusi `std_logic_table` | Teridentifikasi |

## 3. Tipe numeric_std
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `signed_total` | Jumlah deklarasi atau penggunaan tipe `signed` | Teridentifikasi |
| `unsigned_total` | Jumlah deklarasi atau penggunaan tipe `unsigned` | Teridentifikasi |

## 4. Operator Aritmetika IEEE
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `operator_tambah_total` | Jumlah operator `+` | Teridentifikasi |
| `operator_kurang_total` | Jumlah operator `-` | Teridentifikasi |
| `operator_kali_total` | Jumlah operator `*` | Teridentifikasi |
| `operator_bagi_total` | Jumlah operator `/` | Teridentifikasi |
| `operator_mod_total` | Jumlah operator `mod` | Teridentifikasi |
| `operator_rem_total` | Jumlah operator `rem` | Teridentifikasi |
| `operator_pangkat_total` | Jumlah operator `**` | Teridentifikasi |
| `operator_abs_total` | Jumlah operator `abs` | Teridentifikasi |
| `operator_not_total` | Jumlah operator `not` | Teridentifikasi |

## 5. Operator Logika IEEE 1164
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `operator_and_total` | Jumlah operator `and` | Teridentifikasi |
| `operator_or_total` | Jumlah operator `or` | Teridentifikasi |
| `operator_nand_total` | Jumlah operator `nand` | Teridentifikasi |
| `operator_nor_total` | Jumlah operator `nor` | Teridentifikasi |
| `operator_xor_total` | Jumlah operator `xor` | Teridentifikasi |
| `operator_xnor_total` | Jumlah operator `xnor` | Teridentifikasi |
| `operator_sls_total` | Jumlah operator shift left (`sll`, `sla`, `rol`) | Teridentifikasi |
| `operator_srs_total` | Jumlah operator shift right (`srl`, `sra`, `ror`) | Teridentifikasi |

## 6. Operator Relasional & Kesetaraan
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `operator_sama_total` | Jumlah operator `=` | Teridentifikasi |
| `operator_tidak_sama_total` | Jumlah operator `/=` | Teridentifikasi |
| `operator_kurang_dari_total` | Jumlah operator `<` | Teridentifikasi |
| `operator_lebih_dari_total` | Jumlah operator `>` | Teridentifikasi |
| `operator_kurang_sama_total` | Jumlah operator `<=` | Teridentifikasi |
| `operator_lebih_sama_total` | Jumlah operator `>=` | Teridentifikasi |

## 7. Konversi Tipe
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `konversi_integer_total` | Jumlah konversi ke/dari `integer` | Teridentifikasi |
| `konversi_bit_total` | Jumlah konversi ke/dari `bit` | Teridentifikasi |
| `konversi_std_logic_vector_total` | Jumlah konversi ke/dari `std_logic_vector` | Teridentifikasi |
| `konversi_signed_unsigned_total` | Jumlah konversi antara `signed` dan `unsigned` | Teridentifikasi |

## 8. Fungsi & Prosedur Pustaka
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `fungsi_to_integer_total` | Jumlah pemanggilan `to_integer` | Teridentifikasi |
| `fungsi_to_unsigned_total` | Jumlah pemanggilan `to_unsigned` | Teridentifikasi |
| `fungsi_to_signed_total` | Jumlah pemanggilan `to_signed` | Teridentifikasi |
| `fungsi_resize_total` | Jumlah pemanggilan `resize` | Teridentifikasi |
| `fungsi_unsigned_total` | Jumlah pemanggilan `unsigned` | Teridentifikasi |
| `fungsi_signed_total` | Jumlah pemanggilan `signed` | Teridentifikasi |
| `fungsi_rising_edge_total` | Jumlah pemanggilan `rising_edge` | Teridentifikasi |
| `fungsi_falling_edge_total` | Jumlah pemanggilan `falling_edge` | Teridentifikasi |
| `prosedur_read_total` | Jumlah pemanggilan prosedur `read` (textio) | Teridentifikasi |
| `prosedur_write_total` | Jumlah pemanggilan prosedur `write` (textio) | Teridentifikasi |

## 9. VITAL & Timing (IEEE 1076.6)
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `vital_timing_check_total` | Jumlah pemeriksaan timing VITAL | Teridentifikasi |
| `vital_path_delay_total` | Jumlah path delay VITAL | Teridentifikasi |
| `vital_tpd_total` | Jumlah propagasi delay `tp` | Teridentifikasi |

## 10. PSL / Assertion Formal (IEEE 1800)
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `psl_assert_total` | Jumlah properti PSL `assert` | Teridentifikasi |
| `psl_assume_total` | Jumlah properti PSL `assume` | Teridentifikasi |
| `psl_cover_total` | Jumlah properti PSL `cover` | Teridentifikasi |
| `psl_restrict_total` | Jumlah properti PSL `restrict` | Teridentifikasi |

## 11. Status Implementasi Mivon
- [x] Deteksi library IEEE yang digunakan (`std_logic_1164`, `numeric_std`, dll.) - via `library`/`use` parsing
- [x] Deteksi tipe `std_logic`, `std_logic_vector`, `signed`, `unsigned` - via tipe parsing
- [x] Deteksi operator logika dan aritmetika IEEE - via operator parsing
- [x] Deteksi fungsi konversi (`to_integer`, `to_unsigned`, `resize`, dll.) - via identifier parsing
- [x] Deteksi fungsi tepi clock (`rising_edge`, `falling_edge`) - via identifier parsing
- [x] Deteksi pemeriksaan timing VITAL (parsial) - via delay parsing
- [x] Deteksi properti PSL formal (parsial) - via assert parsing
- [x] Tidak ada semantik pustaka IEEE penuh (hanya ekstraksi metrik)

---
## Implementasi Stage 1-3 (Selesai)
- Library/use klausa parsing (IEEE library detection)
- Tipe std_logic, std_logic_vector parsing dengan range
- Operator logika (and, or, nand, nor, xor, xnor, not) parsing
- Fungsi identifier parsing (rising_edge, falling_edge, to_integer, dll.)
- Test bench menggunakan `ieee.std_logic_1164` library

File: `doc/metrix_vdhl/07_metrix_ieee.md`
Versi: 1.1
Standar: IEEE 1164, 1076.2, 1076.6, 1800