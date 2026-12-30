use super::*;
use super::caret_width_utf16;
use super::symbol::byte_col_to_utf16;

                    insert_text_format: snippet.map(|_| InsertTextFormat::SNIPPET),

/// Apply an incremental text change to a document string (LSP-18).
fn apply_text_change(text: &mut String, range: Range, new_text: &str) {
    // Convert (line, character) to byte offset.
    let start_offset = position_to_offset(text, range.start);
    let end_offset = position_to_offset(text, range.end);

    // Replace the byte range.
    if start_offset <= end_offset && end_offset <= text.len() {
        text.replace_range(start_offset..end_offset, new_text);
    }
}

/// Convert a Position (line, character) to a byte offset in the text.
///
/// LSP-27/29: pos.character adalah kolom UTF-16, sedangkan slicing String
/// butuh offset byte. Fungsi ini juga menangani LF maupun CRLF: str::lines()
/// membuang '\r', sehingga akumulasi len+1 menggeser offset pada dokumen
/// CRLF — edit mendarat di tengah karakter dan replace_range panic.
/// Lebar (unit UTF-16) karakter pada kolom byte `byte_col` — untuk range
/// caret diagnostic. Emoji = 2 agar range tidak membelah surrogate pair.
/// Kolom di luar baris / bukan batas karakter = 1 (kolom lexer selalu di
/// batas karakter, jadi kasus itu hanya jaring pengaman).
pub(crate) fn caret_width_utf16(line: &str, byte_col: u32) -> u32 {
    line.get(byte_col as usize..)
        .and_then(|rest| rest.chars().next())
        .map(|c| c.len_utf16() as u32)
        .unwrap_or(1)
}

fn position_to_offset(text: &str, pos: Position) -> usize {
    let mut line_start = 0usize;
    for (i, raw) in text.split_inclusive('\n').enumerate() {
        if i == pos.line as usize {
            // '\r' hanya bagian pemisah bila chunk memang diakhiri '\n'
            // (lone CR di akhir file tetap dihitung sebagai karakter).
            let content = match raw.strip_suffix('\n') {
                Some(rest) => rest.strip_suffix('\r').unwrap_or(rest),
                None => raw,
            };
            let byte = completions::utf16_index_to_byte(content, pos.character as usize);
            return line_start + byte;
        }
        line_start += raw.len();
    }
    // Baris di luar jangkauan -> clamp ke akhir teks (edit dianggap di EOF).
    text.len()
}

/// LSP-24: Compute selection range — nested ranges from word → line → scope.
fn compute_selection_range(text: &str, line: u32, character: u32) -> SelectionRange {
    let lines: Vec<&str> = text.lines().collect();
    let line_idx = line as usize;

    // Innermost: the word at cursor.
    let word_range = if let Some(line_text) = lines.get(line_idx) {
        let bytes = line_text.as_bytes();
        let ch = completions::utf16_index_to_byte(line_text, character as usize);
        let is_ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
        let mut start = ch.min(bytes.len());
        while start > 0 && is_ident(bytes[start - 1]) {
            start -= 1;
        }
        let mut end = ch.min(bytes.len());
        while end < bytes.len() && is_ident(bytes[end]) {
            end += 1;
        }
        if start < end {
            // start/end = offset byte hasil walk; LSP memakai kolom UTF-16.
            let start_col = line_text[..start].encode_utf16().count() as u32;
            let end_col = line_text[..end].encode_utf16().count() as u32;
            Range::new(Position::new(line, start_col), Position::new(line, end_col))
        } else {
            // Tidak ada identifier: pilih karakter di kursor. Lebar = unit
            // UTF-16 karakter itu (emoji = 2) agar tidak membelah surrogate
            // pair; kursor di akhir baris memakai lebar 1.
            let width = line_text
                .get(ch..)
                .and_then(|rest| rest.chars().next())
                .map(|c| c.len_utf16() as u32)
                .unwrap_or(1);
            Range::new(
                Position::new(line, character),
                Position::new(line, character + width),
            )
        }
    } else {
        Range::new(
            Position::new(line, character),
            Position::new(line, character + 1),
        )
    };

    // Middle: the entire line (kolom = jumlah unit UTF-16, bukan byte).
    let line_range = Range::new(
        Position::new(line, 0),
        Position::new(
            line,
            lines
                .get(line_idx)
                .map(|l| l.encode_utf16().count() as u32)
                .unwrap_or(0),
        ),
    );

    // Outermost: enclosing scope (module/class/function/end → start).
    let scope_range = find_enclosing_scope(&lines, line_idx).unwrap_or(Range::new(
        Position::new(0, 0),
        Position::new(lines.len() as u32, 0),
    ));

    // Spec LSP: range teratas = yang TERKECIL; parent = range yang memuatnya.
    // Urutan: word → line → scope (sebelumnya terbalik sehingga Expand
    // Selection langsung memilih seluruh module).
    SelectionRange {
        range: word_range,
        parent: Some(Box::new(SelectionRange {
            range: line_range,
            parent: Some(Box::new(SelectionRange {
                range: scope_range,
                parent: None,
            })),
        })),
    }
}

/// Find the enclosing scope range for a given line.
fn find_enclosing_scope(lines: &[&str], target_line: usize) -> Option<Range> {
    // EOF setelah newline terakhir: posisi sah tapi tidak ada baris →
    // tanpa guard ini lines[i] panic (request selectionRange di ujung file).
    if target_line >= lines.len() {
        return None;
    }
    const OPEN_KW: &[&str] = &[
        "module",
        "macromodule",
        "interface",
        "package",
        "class",
        "checker",
        "function",
        "task",
        "program",
    ];
    const CLOSE_KW: &[&str] = &[
        "endmodule",
        "endinterface",
        "endpackage",
        "endclass",
        "endchecker",
        "endfunction",
        "endtask",
        "endprogram",
    ];

    // Walk backward from target line to find opening keyword.
    let mut depth = 0i32;
    for i in (0..=target_line).rev() {
        let trimmed = lines[i].trim();
        let first = trimmed.split_whitespace().next().unwrap_or("");
        if CLOSE_KW.contains(&first) {
            depth += 1;
        } else if OPEN_KW.contains(&first) {
            if depth == 0 {
                // Found the opening keyword. Now find the matching end.
                let mut end_depth = 0i32;
                for (j, line) in lines.iter().enumerate().skip(i) {
                    let t = line.trim();
                    let f = t.split_whitespace().next().unwrap_or("");
                    if OPEN_KW.contains(&f) {
                        end_depth += 1;
                    } else if CLOSE_KW.contains(&f) {
                        end_depth -= 1;
                        if end_depth == 0 {
                            return Some(Range::new(
                                Position::new(i as u32, 0),
                                // Kolom akhir = jumlah unit UTF-16 (bukan byte).
                                Position::new(j as u32, line.encode_utf16().count() as u32),
                            ));
                        }
                    }
                }
                // Unclosed scope.
                return Some(Range::new(
                    Position::new(i as u32, 0),
                    Position::new(lines.len() as u32, 0),
                ));
            } else {
                depth -= 1;
            }
        }
    }
    None
}

/// LSP-22: Compute document colors from hex color literals.
fn compute_document_colors(text: &str) -> Vec<ColorInformation> {
    let mut colors = Vec::new();
    for (line_idx, line) in text.lines().enumerate() {
        // Skip comments.
        let trimmed = line.trim_start();
        if trimmed.starts_with("//") {
            continue;
        }
        // Find #RRGGBB patterns.
        // LSP-27: i dari match_indices adalah offset BYTE, sedangkan kolom LSP
        // adalah kolom UTF-16. Ambil 6 karakter (bukan 6 byte) supaya
        // pemotongan tidak panic di tengah karakter multi-byte (#abcdee-acute).
        for (i, _) in line.match_indices('#') {
            let start_char = line[..i].encode_utf16().count() as u32;
            let hex: String = line[i + 1..].chars().take(6).collect();
            if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                continue;
            }
            let parse = |s: &str| u8::from_str_radix(s, 16).ok();
            if let (Some(r), Some(g), Some(b)) =
                (parse(&hex[0..2]), parse(&hex[2..4]), parse(&hex[4..6]))
            {
                colors.push(ColorInformation {
                    range: Range::new(
                        Position::new(line_idx as u32, start_char),
                        Position::new(line_idx as u32, start_char + 7),
                    ),
                    color: lsp_types::Color {
                        red: r as f32 / 255.0,
                        green: g as f32 / 255.0,
                        blue: b as f32 / 255.0,
                        alpha: 1.0,
                    },
                });
            }
        }
    }
