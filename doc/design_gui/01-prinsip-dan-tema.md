# 01 — Prinsip Desain & Tema (Hitam/Putih)

## Prinsip

1. **Monokrom murni.** Hanya hitam, putih, dan abu-abu. Tidak ada warna aksen
   berwarna. Status dibedakan lewat ikon, label teks, ketebalan garis, dan
   kontras latar — bukan hue.
2. **Mode malam (hitam) adalah default.** Mode terang (putih) dipilih manual.
3. **Konsisten dengan shell.** Setiap workspace memakai 5 zona yang sama:
   global sidebar, top navbar, main canvas, inspector, bottom panel, status bar.
4. **Padat tapi lega.** UI untuk engineer: informasi rapat, baris tabel 24–28 px,
   namun jarak antar-zona jelas lewat border halus dan permukaan berbeda.
5. **Jujur terhadap data.** Tidak ada angka dummy. Sumber belum ada → empty
   state. Data turunan → label "estimasi".
6. **Virtualisasi.** List panjang (file, hierarchy, signal, netlist, event)
   merender subset + scroll, bukan ribuan elemen sekaligus.
7. **Setiap halaman satu tanggung jawab**, dipisah ke file modul sendiri.

## Token warna

### Mode Gelap — default (`Dark / Night`)

| Token | Hex | Pemakaian |
|-------|-----|-----------|
| `bg` | `#000000` | Latar aplikasi |
| `surface` | `#0A0A0A` | Header, sidebar, status bar, panel bawah |
| `card` | `#121212` | Kartu panel, canvas |
| `card_alt` | `#0D0D0D` | Baris header tabel, inset |
| `hover` | `#1F1F1F` | Hover baris/item non-aktif |
| `border` | `#2A2A2A` | Border utama |
| `border_soft` | `#1C1C1C` | Pemisah header kartu |
| `text` | `#FFFFFF` | Teks utama |
| `text_muted` | `#B3B3B3` | Teks sekunder |
| `text_dim` | `#737373` | Label, placeholder, disabled |
| `accent` | `#FFFFFF` | Item aktif, fokus, garis aktif |
| `accent_soft` | `#1A1A1A` | Latar item aktif (putih di atas hitam) |

Status monokrom:

| Status | Representasi |
|--------|--------------|
| OK / pass | Ikon `✓` + teks `#FFFFFF` |
| Warning | Ikon `!` + border kiri putih tebal + label `WARN` |
| Error / fail | Ikon `✕` + latar `#1F1F1F` + teks `#FFFFFF` bold + label `ERR` |
| Info | Teks `#B3B3B3` |
| Stale | Label `STALE` dengan border putus-putus |

### Mode Terang (`Light`)

| Token | Hex |
|-------|-----|
| `bg` | `#FFFFFF` |
| `surface` | `#F7F7F7` |
| `card` | `#FFFFFF` |
| `card_alt` | `#F2F2F2` |
| `hover` | `#E8E8E8` |
| `border` | `#D4D4D4` |
| `border_soft` | `#E5E5E5` |
| `text` | `#000000` |
| `text_muted` | `#4D4D4D` |
| `text_dim` | `#808080` |
| `accent` | `#000000` |
| `accent_soft` | `#E6E6E6` |

Aturan: mode gelap dan terang memakai nama token yang sama; komponen tidak
pernah menulis hex langsung, hanya token.

## Tipografi

| Nama | Ukuran | Pemakaian |
|------|--------|-----------|
| `FONT_XS` | 11 px | Label kolom, metadata, badge |
| `FONT_SM` | 12 px | Isi tabel, navigasi, isi panel |
| `FONT_MD` | 13 px | Judul kartu, tab |
| `FONT_LG` | 15 px | Judul workspace |
| `FONT_XL` | 20 px | Judul halaman |
| `MONO` | 12–13 px | Kode, waveform, netlist, log |

Font monospace untuk: editor, outline path, waveform nilai, netlist, terminal,
log, device tree, register/memory dump.

## Spacing, radius, ukuran shell

| Token | Nilai |
|-------|-------|
| `SP1` | 4 px |
| `SP2` | 8 px |
| `SP3` | 12 px |
| `SP4` | 16 px |
| `SP6` | 24 px |
| `RADIUS_SM` | 6 px |
| `RADIUS_MD` | 8 px |
| `RADIUS_LG` | 12 px |

| Zona | Ukuran |
|------|--------|
| Global sidebar | lebar 56 px (rail ikon) atau 220 px saat di-expand |
| Top navbar | tinggi 44 px |
| Header workspace | tinggi 40 px |
| Inspector | lebar 300–340 px, collapsible |
| Bottom panel | tinggi 160–220 px (default 180 px), collapsible |
| Status bar | tinggi 26 px |
| Baris tabel | tinggi 24–28 px |
| Tab | tinggi 32 px |

## Aturan layout gpui (wajib)

- List panjang wajib dibatasi jumlah baris yang dirender (mis. 100 baris +
  ringkasan "+N lainnya") dan di-virtualisasi per viewport.
- Item dalam `flex_col` berisi banyak baris wajib `.flex_shrink_0()`.
- Scroll hanya pada container ber-tinggi pasti:
  `flex_1().min_h(px(0.0)).overflow_y_scroll()`.
- Jangan menaruh scroll pada `flex_col` yang tingginya tidak definitif.
- Poll event worker hanya me-notify bila ada event yang benar-benar diproses.
- Hover hanya pada item non-aktif; item aktif memakai `accent_soft`.

## Status implementasi

- P0 ✅ Token tema monokrom dinamis diterapkan di `crates/mivon-gui/src/theme.rs` (Dark default, Light, HighContrast via `theme::set_mode`).
