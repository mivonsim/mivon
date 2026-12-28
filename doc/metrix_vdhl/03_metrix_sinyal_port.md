# Metrix VHDL — Sinyal & Port

Referensi standar: IEEE 1076 (Signal, Port, Type, Subtype, Constant, Variable, File).

## 1. Signal (di dalam Architecture)
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `signal_total` | Jumlah total deklarasi `signal` | Teridentifikasi |
| `signal_scalar` | Jumlah signal tipe skalar (bit, boolean, integer, dll.) | Teridentifikasi |
| `signal_vektor` | Jumlah signal tipe vektor (std_logic_vector, bit_vector, dll.) | Teridentifikasi |
| `signal_array` | Jumlah signal tipe array | Teridentifikasi |
| `signal_record` | Jumlah signal tipe record | Teridentifikasi |
| `signal_enumerasi` | Jumlah signal tipe enumerasi | Teridentifikasi |

## 2. Port (di dalam Entity)
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `port_total` | Jumlah total deklarasi `port` | Teridentifikasi |
| `port_scalar` | Jumlah port tipe skalar | Teridentifikasi |
| `port_vektor` | Jumlah port tipe vektor | Teridentifikasi |
| `port_array` | Jumlah port tipe array | Teridentifikasi |
| `port_record` | Jumlah port tipe record | Teridentifikasi |

## 3. Tipe Data
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `tipe_total` | Jumlah total deklarasi `type` / `subtype` | Teridentifikasi |
| `tipe_enumerasi` | Jumlah tipe enumerasi (`is (a, b, c)`) | Teridentifikasi |
| `tipe_record` | Jumlah tipe record | Teridentifikasi |
| `tipe_array` | Jumlah tipe array | Teridentifikasi |
| `tipe_subtype` | Jumlah deklarasi `subtype` | Teridentifikasi |
| `tipe_lainnya` | Jumlah tipe lain (access, file, protected, dll.) | Teridentifikasi |
| `tipe_record_field_total` | Jumlah total field di semua tipe record | Teridentifikasi |

## 4. Constant
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `constant_total` | Jumlah total deklarasi `constant` | Teridentifikasi |
| `constant_dengan_nilai` | Jumlah constant yang memiliki nilai awal (`:=`) | Teridentifikasi |
| `constant_tanpa_nilai` | Jumlah constant tanpa nilai awal | Teridentifikasi |

## 5. Variable
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `variable_total` | Jumlah total deklarasi `variable` | Teridentifikasi |
| `variable_dengan_nilai` | Jumlah variable yang memiliki nilai awal (`:=`) | Teridentifikasi |
| `variable_tanpa_nilai` | Jumlah variable tanpa nilai awal | Teridentifikasi |

## 6. File
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `file_total` | Jumlah total deklarasi `file` | Teridentifikasi |
| `file_dengan_path` | Jumlah file yang memiliki path (`is "..."`) | Teridentifikasi |
| `file_tanpa_path` | Jumlah file tanpa path | Teridentifikasi |

## 7. Alias
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `alias_total` | Jumlah total deklarasi `alias` | Teridentifikasi |
| `alias_dengan_target` | Jumlah alias yang memiliki target (`is <target>`) | Teridentifikasi |

## 8. Attribute
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `attribute_total` | Jumlah total deklarasi `attribute` | Teridentifikasi |
| `attribute_dengan_objek` | Jumlah attribute dengan klausa `of <objek>` | Teridentifikasi |

## 9. Group Template
| Metrik | Deskripsi | Target Mivon |
|--------|-----------|--------------|
| `group_total` | Jumlah total deklarasi `group` | Teridentifikasi |

## 10. Status Implementasi Mivon
- [x] Semua `signal` diidentifikasi dengan nama dan tipe
- [x] Semua `port` diidentifikasi dengan nama, mode, dan tipe
- [x] Semua `type` / `subtype` diidentifikasi dengan nama dan jenis
- [x] Semua `constant`, `variable`, `file`, `alias`, `attribute`, `group` diidentifikasi
- [x] Tipe vektor dengan kurung diidentifikasi (mis. `std_logic_vector(WIDTH-1 downto 0)`)
- [x] 1-based line tracking untuk semua deklarasi

---
## Implementasi Stage 1-3 (Selesai)
- Signal/port parsing dengan tipe lengkap termasuk range (downto/to)
- Constant, variable, file, alias, attribute, group parsing
- Tipe vektor dengan range diekstrak sebagai string lengkap
- IR output: signal count per module, port count per module

File: `doc/metrix_vdhl/03_metrix_sinyal_port.md`
Versi: 1.1
Standar: IEEE 1076