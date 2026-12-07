//! Syntax highlighting sederhana untuk SystemVerilog / Verilog di gpui.
//! Mengembalikan segmen (teks, warna) per baris untuk rendering.

use gpui::Rgba;

/// Kata kunci SystemVerilog / Verilog.
const KEYWORDS: &[&str] = &[
    "module",
    "endmodule",
    "interface",
    "endinterface",
    "package",
    "endpackage",
    "program",
    "endprogram",
    "primitive",
    "endprimitive",
    "always",
    "always_ff",
    "always_comb",
    "always_latch",
    "initial",
    "final",
    "begin",
    "end",
    "if",
    "else",
    "for",
    "while",
    "repeat",
    "case",
    "casez",
    "casex",
    "default",
    "assign",
    "function",
    "endfunction",
    "task",
    "endtask",
    "input",
    "output",
    "inout",
    "parameter",
    "localparam",
    "genvar",
    "logic",
    "reg",
    "wire",
    "tri",
    "tri0",
    "tri1",
    "supply0",
    "supply1",
    "bit",
    "int",
    "integer",
    "byte",
    "shortint",
    "longint",
    "time",
    "real",
    "signed",
    "unsigned",
    "var",
    "void",
    "import",
    "export",
    "typedef",
    "enum",
    "struct",
    "union",
    "class",
    "endclass",
    "return",
    "break",
    "continue",
];

/// Warna untuk setiap kategori token.
static KEYWORD_COLOR: Rgba = Rgba {
    r: 1.0,
    g: 0.47,
    b: 0.78,
    a: 1.0,
};
static NUMBER_COLOR: Rgba = Rgba {
    r: 0.74,
    g: 0.58,
    b: 0.98,
    a: 1.0,
};
#[allow(dead_code)]
static STRING_COLOR: Rgba = Rgba {
    r: 0.56,
    g: 0.74,
    b: 0.73,
    a: 1.0,
};
static COMMENT_COLOR: Rgba = Rgba {
    r: 0.38,
    g: 0.45,
    b: 0.65,
    a: 1.0,
};
static IDENT_COLOR: Rgba = Rgba {
    r: 0.97,
    g: 0.97,
    b: 0.95,
    a: 1.0,
};

/// Satu segmen teks dengan warna.
#[derive(Debug, Clone)]
pub struct HighlightSegment {
    pub text: String,
    pub color: Rgba,
}

/// Highlight satu baris kode. Mengembalikan daftar segmen (teks, warna).
pub fn highlight_line(line: &str) -> Vec<HighlightSegment> {
    let mut segments: Vec<HighlightSegment> = Vec::new();
    let trimmed = line.trim_start();

    // Komentar
    if let Some(rest) = trimmed.strip_prefix("//") {
        segments.push(HighlightSegment {
            text: format!("//{}", rest),
            color: COMMENT_COLOR,
        });
        return segments;
    }

    // Pisahkan token berdasarkan whitespace dan simbol
    let mut i = 0;
    let bytes = line.as_bytes();
    let n = bytes.len();

    while i < n {
        // Skip whitespace
        if bytes[i].is_ascii_whitespace() {
            segments.push(HighlightSegment {
                text: bytes[i..i + 1].iter().map(|&b| b as char).collect(),
                color: IDENT_COLOR,
            });
            i += 1;
            continue;
        }

        // Simbol tunggal
        if !bytes[i].is_ascii_alphanumeric() && bytes[i] != b'_' {
            segments.push(HighlightSegment {
                text: bytes[i..i + 1].iter().map(|&b| b as char).collect(),
                color: IDENT_COLOR,
            });
            i += 1;
            continue;
        }

        // Kata / angka
        let mut j = i;
        while j < n && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
            j += 1;
        }
        let token = &line[i..j];

        if KEYWORDS.contains(&token) {
            segments.push(HighlightSegment {
                text: token.to_string(),
                color: KEYWORD_COLOR,
            });
        } else if token.bytes().all(|b| b.is_ascii_digit()) {
            segments.push(HighlightSegment {
                text: token.to_string(),
                color: NUMBER_COLOR,
            });
        } else {
            segments.push(HighlightSegment {
                text: token.to_string(),
                color: IDENT_COLOR,
            });
        }
        i = j;
    }

    segments
}
