# Metrix VHDL — Semantik & Simulasi

Referensi standar: IEEE 1076 (Delay, Attribute, Assertion, Predefined Attributes).

## 1. Delay Model
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `delay_transport_total` | Jumlah penetapan dengan transport delay (`after`) | Teridentifikasi |
| `delay_inertial_total` | Jumlah penetapan dengan inertial delay (default) | Teridentifikasi |
| `delay_nilai_total` | Jumlah total ekspresi delay yang dievaluasi | Teridentifikasi |
| `delay_rejected_total` | Jumlah sinyal yang ditolak karena `rejected` | Teridentifikasi |

## 2. Predefined Signal Attributes
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `attr_event_total` | Jumlah penggunaan atribut `'event` | Teridentifikasi |
| `attr_last_total` | Jumlah penggunaan atribut `'last` | Teridentifikasi |
| `attr_active_total` | Jumlah penggunaan atribut `'active` | Teridentifikasi |
| `attr_quiet_total` | Jumlah penggunaan atribut `'quiet` | Teridentifikasi |
| `attr_stable_total` | Jumlah penggunaan atribut `'stable` | Teridentifikasi |
| `attr_transaction_total` | Jumlah penggunaan atribut `'transaction` | Teridentifikasi |
| `attr_driving_total` | Jumlah penggunaan atribut `'driving` | Teridentifikasi |
| `attr_driving_value_total` | Jumlah penggunaan atribut `'driving_value` | Teridentifikasi |
| `attr_delayed_total` | Jumlah penggunaan atribut `'delayed` | Teridentifikasi |

## 3. Multi-Valued Logic (IEEE 1164)
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `nilai_U_total` | Jumlah literal `'U` (uninitialized) | Teridentifikasi |
| `nilai_X_total` | Jumlah literal `'X` (unknown) | Teridentifikasi |
| `nilai_0_total` | Jumlah literal `'0` | Teridentifikasi |
| `nilai_1_total` | Jumlah literal `'1` | Teridentifikasi |
| `nilai_Z_total` | Jumlah literal `'Z` (high impedance) | Teridentifikasi |
| `nilai_W_total` | Jumlah literal `'W` (weak unknown) | Teridentifikasi |
| `nilai_L_total` | Jumlah literal `'L` (weak 0) | Teridentifikasi |
| `nilai_H_total` | Jumlah literal `'H` (weak 1) | Teridentifikasi |
| `nilai_dash_total` | Jumlah literal `'-'` (don't care) | Teridentifikasi |

## 4. Assertion Severity
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `assert_note_total` | Jumlah assert dengan severity `note` | Teridentifikasi |
| `assert_warning_total` | Jumlah assert dengan severity `warning` | Teridentifikasi |
| `assert_error_total` | Jumlah assert dengan severity `error` | Teridentifikasi |
| `assert_failure_total` | Jumlah assert dengan severity `failure` | Teridentifikasi |
| `assert_tanpa_severity` | Jumlah assert tanpa klausa severity | Teridentifikasi |

## 5. Driver & Resolution
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `driver_total` | Jumlah total driver (sumber penetapan) per sinyal | Teridentifikasi |
| `driver_multi_total` | Jumlah sinyal yang memiliki lebih dari satu driver | Teridentifikasi |
| `driver_resolusi_total` | Jumlah sinyal dengan fungsi resolusi (`resolved`) | Teridentifikasi |
| `sinyal_terkendala` | Jumlah sinyal yang tidak memiliki driver | Teridentifikasi |

## 6. Wait & Sensitivity Semantik
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `wait_on_sinyal_total` | Jumlah total sinyal dalam klausa `wait on` | Teridentifikasi |
| `wait_until_kondisi_total` | Jumlah total kondisi dalam klausa `wait until` | Teridentifikasi |
| `wait_for_waktu_total` | Jumlah total durasi dalam klausa `wait for` | Teridentifikasi |
| `sensitivity_dinamis` | Apakah sensitivity list dievaluasi secara dinamis | true/false |

## 7. Concurrent vs Sequential
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `assign_konkuren_total` | Jumlah penetapan konkuren (diluar process) | Teridentifikasi |
| `assign_sequensial_total` | Jumlah penetapan sekensial (di dalam process) | Teridentifikasi |
| `proses_dengan_assign` | Jumlah process yang memiliki penetapan sinyal | Teridentifikasi |
| `proses_dengan_variabel` | Jumlah process yang memiliki penetapan variabel | Teridentifikasi |

## 8. Status Implementasi Mivon
- [x] Deteksi delay model (transport/inertial) - via `after` parsing
- [x] Deteksi atribut predefined sinyal (`'event`, `'last`, dll.) - via `Token::Tick`
- [x] Deteksi nilai multi-valued logic (`'U`, `'X`, `'0`, `'1`, `'Z`, dll.) - via `Token::CharLit`
- [x] Deteksi severity assert (`note`, `warning`, `error`, `failure`) - via assert statement parsing
- [x] Deteksi driver per sinyal dan resolusi multi-driver - via signal assignment tracking
- [x] Deteksi `wait on` / `until` / `for` dengan semantik - via wait statement parsing
- [x] Pembedaan penetapan konkuren vs sekensial - via SignalAssign vs VariableAssign
- [x] Simulasi VHDL dengan `--sim` flag - eksekusi process, signal assignment, if/case, wait
- [x] `--print-state` dan `--print-signal` untuk output nilai sinyal setelah simulasi

---
## Implementasi Stage 1-4 (Selesai)
- Wait statement: `wait`, `wait on`, `wait until`, `wait for` dengan time value
- Assert statement dengan condition, report, severity
- Signal assignment dengan expression parsing (termasuk aggregate `others => '0'`)
- Multi-valued logic literal parsing (`'0`, `'1`, `'Z`, dll.)
- Error reporting dengan line/col akurat untuk semua pernyataan semantik
- VHDL simulation engine integration: process execution, signal state tracking
- CLI flags: `--sim`, `--sim-time`, `--print-state`, `--print-signal`
- 9 VHDL test benches di examples/vhdl/: minimal, counter, basic_gates, system, fsm, shift_reg, seq_shift_reg, decoder, alu, counter_tb

File: `doc/metrix_vdhl/06_metrix_semantik.md`
Versi: 1.2
Standar: IEEE 1076, IEEE 1164