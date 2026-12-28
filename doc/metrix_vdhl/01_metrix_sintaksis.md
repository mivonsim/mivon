# Metrix VHDL — Sintaksis & Lexikal

Referensi standar: IEEE 1076 (VHDL Language Reference Manual).

## 1. Token
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `token_total` | Jumlah total token dalam source file | Teridentifikasi |
| `token_kata_kunci` | Jumlah kata kunci VHDL (mis. `entity`, `architecture`, `process`) | Teridentifikasi |
| `token_identifikasi` | Jumlah identifikasi (nama entitas, sinyal, port, dll.) | Teridentifikasi |
| `token_literal` | Jumlah literal (angka, string, bit, karakter) | Teridentifikasi |
| `token_operator` | Jumlah operator (`<=`, `:=`, `=`, `/=`, `<`, `>`, `and`, `or`, dll.) | Teridentifikasi |
| `token_pemisah` | Jumlah pemisah (`;`, `:`, `(`, `)`, `,`, `.`, `'`) | Teridentifikasi |
| `token_komentar` | Jumlah komentar baris (`--`) | Teridentifikasi |
| `token_tidak_dikenal` | Jumlah token yang tidak dikenali oleh lexer | Harus 0 |

## 2. Karakter & Baris
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `baris_total` | Jumlah total baris dalam file | Teridentifikasi |
| `baris_kode` | Jumlah baris kode (tanpa komentar dan kosong) | Teridentifikasi |
| `baris_komentar` | Jumlah baris komentar (`--`) | Teridentifikasi |
| `baris_kosong` | Jumlah baris kosong | Teridentifikasi |
| `karakter_total` | Jumlah total karakter | Teridentifikasi |
| `panjang_baris_maks` | Panjang baris terpanjang (karakter) | Teridentifikasi |

## 3. Identifier
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `identifikasi_unik` | Jumlah identifikasi unik | Teridentifikasi |
| `identifikasi_duplikat` | Jumlah identifikasi yang muncul lebih dari sekali | Teridentifikasi |
| `panjang_identifikasi_maks` | Panjang identifikasi terpanjang | Teridentifikasi |
| `identifikasi_backslash` | Jumlah identifikasi dengan escape `\` (extended identifier) | Teridentifikasi |

## 4. Case Sensitivity
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `kata_kunci_upper` | Jumlah kata kunci huruf besar | Teridentifikasi |
| `kata_kunci_lower` | Jumlah kata kunci huruf kecil | Teridentifikasi |
| `kata_kunci_mixed` | Jumlah kata kunci campuran | Teridentifikasi |
| `identifikasi_case_insensitif` | Apakah pemrosesan case-insensitif aktif | true |

## 5. Status Implementasi Mivon
- [ ] Lexer mengidentifikasi semua kata kunci IEEE 1076
- [ ] Lexer menangani extended identifier (dengan backslash)
- [x] Lexer menangani komentar `--` hingga akhir baris (termasuk komentar berurutan)
- [x] Lexer melacak nomor baris dan kolom dengan akurat (1-based)
- [x] Tidak ada token yang tidak dikenali pada input VHDL valid (error dengan line/col)

---
## Implementasi Stage 1 (Selesai)
- `VhdlScanError::Unterminated` sekarang menyertakan `name`, `line`, `column`
- Lexer `skip_comment()` di-loop untuk menangani komentar berurutan
- Error parsing render dengan format `┌─ file:line:col` dan `│` penanda posisi
- CLI `--ast` flag untuk output AST parser lengkap
- `consume_ident()` menerima keyword sebagai identifier (mis. `out` sebagai nama port)
- `parse_value_expr()` / `parse_value_expr_until()` untuk ekspresi dengan tanda kurung
- Generate statement: `label : for i in range generate ... end generate`
- Component instantiation: `label : component port map (...)`

File: `doc/metrix_vdhl/01_metrix_sintaksis.md`
Versi: 1.1
Standar: IEEE 1076