use super::*;

/// -> ["ieee.std_logic_1164.all"]. Boundary kata dijaga agar substring
/// (mis. `reuse`, `because`) tak ikut terhitung. Komentar `--` diabaikan.
pub(crate) fn extract_clauses(src: &str) -> (Vec<String>, Vec<String>) {
    let stripped = strip_comments(src);
    let low = stripped.to_ascii_lowercase();
    let mut libs = Vec::new();
    let mut uses = Vec::new();
    let boundary_ok = |abs: usize, after_idx: usize| {
        let before_ok = abs == 0
            || !stripped[..abs]
                .chars()
                .last()
                .map(|c| c.is_alphanumeric() || c == '_')
                .unwrap_or(false);
        let after_ok = after_idx >= stripped.len()
            || !stripped[after_idx..]
                .chars()
                .next()
                .map(|c| c.is_alphanumeric() || c == '_')
                .unwrap_or(false);
        before_ok && after_ok
    };
    // `library <nama>[, <nama>...];`
    let mut pos = 0usize;
    while let Some(p) = low[pos..].find("library") {
        let abs = pos + p;
        let after_idx = abs + "library".len();
        if boundary_ok(abs, after_idx) {
            if let Some(semi) = stripped[after_idx..].find(';') {
                let seg = &stripped[after_idx..after_idx + semi];
                for name in seg.split(',') {
                    let name = name.trim();
                    if !name.is_empty()
                        && name
                            .chars()
                            .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
                    {
                        libs.push(name.to_string());
                    }
                }
                pos = after_idx + semi + 1;
            } else {
                break;
            }
        } else {
            pos = after_idx;
        }
    }
    // `use <path>;`
    let mut pos = 0usize;
    while let Some(p) = low[pos..].find("use") {
        let abs = pos + p;
        let after_idx = abs + "use".len();
        if boundary_ok(abs, after_idx) {
            if let Some(semi) = stripped[after_idx..].find(';') {
                let seg = stripped[after_idx..after_idx + semi].trim();
                if !seg.is_empty() {
                    uses.push(seg.to_string());
                }
                pos = after_idx + semi + 1;
            } else {
                break;
            }
        } else {
            pos = after_idx;
        }
    }
    (libs, uses)
}

/// Ekstrak deklarasi port dari body entitas (stage 2, kasar).
///
/// Menemukan klausa `port (...)`, mencocokkan tanda kurung bersarang, lalu
/// tiap segmen yang dipisahkan `;` sebelum `:` adalah daftar nama (bisa
/// beberapa dipisah koma); setelah `:` adalah `mode tipe`. Tipe berikut
/// boleh mengandung kurung (mis. `std_logic_vector(7 downto 0)`), karena
/// name diambil sebelum `:` pertama. Komentar `--` di body diabaikan.
pub(crate) fn extract_ports(body: &str) -> Vec<VhdlPort> {
    let stripped = strip_comments(body);
    let low = stripped.to_ascii_lowercase();
    let pos = match low.find("port") {
        Some(p) => p,
        None => return Vec::new(),
    };
    let open = match stripped[pos..].find('(') {
        Some(o) => pos + o,
        None => return Vec::new(),
    };
    // Cocokkan kurung bersarang untuk menemukan `)` penutup klausa.
    let mut depth = 0i32;
    let mut close = None;
    for (idx, c) in stripped[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(open + idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = match close {
        Some(c) => c,
        None => return Vec::new(),
    };
    let inner = &stripped[open + 1..close];
    let mut ports = Vec::new();
    for seg in inner.split(';') {
        let colon = match seg.find(':') {
            Some(c) => c,
            None => continue,
        };
        let after = seg[colon + 1..].trim();
        // mode = kata pertama; sisanya = tipe.
        let mut parts = after.split_whitespace();
        let mode = parts.next().unwrap_or("").to_ascii_lowercase();
        let type_name = parts.next().unwrap_or("").to_string();
        if mode.is_empty() {
            continue;
        }
        for name in seg[..colon].split(',') {
            let name = name.trim();
            if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                ports.push(VhdlPort {
                    name: name.to_string(),
                    mode: mode.clone(),
                    type_name: type_name.clone(),
                });
            }
        }
    }
    ports
}

/// Ekstrak deklarasi generic dari body entitas (stage 3, kasar).
///
/// Sama seperti `extract_ports` namun untuk klausa `generic (...)`: tiap
/// segmen dipisahkan `;`; nama sebelum `:` (bisa beberapa dipisah koma),
/// tipe sesudah `:`. Generic VHDL tidak punya mode. Tipe berikut boleh
/// mengandung kurung (mis. `std_logic_vector(7 downto 0)`), karena nama
/// diambil sebelum `:` pertama. Default `:= nilai` diabaikan (di luar tipe).
/// Komentar `--` di body diabaikan.
pub(crate) fn extract_generics(body: &str) -> Vec<VhdlGeneric> {
    let stripped = strip_comments(body);
    let low = stripped.to_ascii_lowercase();
    let pos = match low.find("generic") {
        Some(p) => p,
        None => return Vec::new(),
    };
    let open = match stripped[pos..].find('(') {
        Some(o) => pos + o,
        None => return Vec::new(),
    };
    // Cocokkan kurung bersarang untuk menemukan `)` penutup klausa.
    let mut depth = 0i32;
    let mut close = None;
    for (idx, c) in stripped[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(open + idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = match close {
        Some(c) => c,
        None => return Vec::new(),
    };
    let inner = &stripped[open + 1..close];
    let mut gens = Vec::new();
    for seg in inner.split(';') {
        let colon = match seg.find(':') {
            Some(c) => c,
            None => continue,
        };
        let after = seg[colon + 1..].trim();
        let type_name = after.split_whitespace().next().unwrap_or("").to_string();
        if type_name.is_empty() {
            continue;
        }
        for name in seg[..colon].split(',') {
            let name = name.trim();
            if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                gens.push(VhdlGeneric {
                    name: name.to_string(),
                    type_name: type_name.clone(),
                });
            }
        }
    }
    gens
}

/// Ekstrak deklarasi sinyal dari body arsitektur (stage 4, kasar).
///
/// Mencari keyword `signal` (dengan boundary kata utuh), lalu deklarasi
/// `signal <nama> : <tipe> ;` — nama sebelum `:` (bisa beberapa dipisah
/// koma), tipe sesudah `:`. Tipe berikut boleh mengandung kurung (mirip
/// port stage 2). Komentar `--` di body diabaikan. Sinyal dideklarasikan
/// di bagian deklaratif arsitektur (sebelum `begin`); keyword `signal`
/// di luar konteks itu tetap diambil (stub kasar).
pub(crate) fn extract_signals(body: &str) -> Vec<VhdlSignal> {
    let is_ident = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_');
    let stripped = strip_comments(body);
    let low = stripped.to_ascii_lowercase();
    let mut signals = Vec::new();
    let mut pos = 0usize;
    while let Some(p) = low[pos..].find("signal") {
        let abs = pos + p;
        // Boundary kata: karakter sebelum/sepenuhnya bukan alphanumeric/`_`.
        let before_ok = abs == 0
            || !stripped[..abs]
                .chars()
                .last()
                .map(|c| c.is_alphanumeric() || c == '_')
                .unwrap_or(false);
        let after_idx = abs + "signal".len();
        let after_ok = after_idx >= stripped.len()
            || !stripped[after_idx..]
                .chars()
                .next()
                .map(|c| c.is_alphanumeric() || c == '_')
                .unwrap_or(false);
        if before_ok && after_ok {
            if let Some(semi) = stripped[after_idx..].find(';') {
                let decl = &stripped[after_idx..after_idx + semi];
                if let Some(colon) = decl.find(':') {
                    let type_name = decl[colon + 1..]
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .to_string();
                    for name in decl[..colon].split(',') {
                        let name = name.trim();
                        if is_ident(name) {
                            signals.push(VhdlSignal {
                                name: name.to_string(),
                                type_name: type_name.clone(),
                            });
                        }
                    }
                }
                pos = after_idx + semi + 1;
            } else {
                break;
            }
        } else {
            pos = after_idx;
        }
    }
    signals
}

/// Ekstrak deklarasi komponen dari body arsitektur (stage 5, kasar).
///
/// Mencari keyword `component` (dengan boundary kata utuh), lalu nama
/// komponen (word setelah `component`), lalu klausa `end component`
/// penutup. Port di dalam komponen diekstrak via `extract_ports` (sama
/// seperti port entitas). `start_line` = nomor baris (1-based) karakter
/// pertama `body` — dipakai menghitung baris komponen secara absolut.
pub(crate) fn extract_components(body: &str, start_line: usize) -> Vec<VhdlComponent> {
    let stripped = strip_comments(body);
    let low = stripped.to_ascii_lowercase();
    let mut comps = Vec::new();
    let mut pos = 0usize;
    while let Some(p) = low[pos..].find("component") {
        let abs = pos + p;
        let before_ok = abs == 0
            || !stripped[..abs]
                .chars()
                .last()
                .map(|c| c.is_alphanumeric() || c == '_')
                .unwrap_or(false);
        let after_idx = abs + "component".len();
        let after_ok = after_idx >= stripped.len()
            || !stripped[after_idx..]
                .chars()
                .next()
                .map(|c| c.is_alphanumeric() || c == '_')
                .unwrap_or(false);
        if before_ok && after_ok {
            let cname = stripped[after_idx..]
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_string();
            let name_ok =
                !cname.is_empty() && cname.chars().all(|c| c.is_alphanumeric() || c == '_');
            if name_ok {
                if let Some(end_pos) = low[abs..].find("end component") {
                    let comp_end = abs + end_pos;
                    let inner = &stripped[after_idx..comp_end];
                    let ports = extract_ports(inner);
                    let line = start_line + stripped[..abs].matches('\n').count();
                    comps.push(VhdlComponent {
                        name: cname,
                        line,
                        ports,
                    });
                    pos = comp_end + "end component".len();
                } else {
                    break;
                }
            } else {
                pos = after_idx;
            }
        } else {
            pos = after_idx;
        }
    }
    comps
}

/// Ekstrak deklarasi process dari body arsitektur (stage 6, kasar).
///
/// Mencari keyword `process` (boundary kata utuh). Label diambil dari
/// pola `label : process` (kata tepat sebelum `:` yang diikuti langsung
/// `process`). Sensitivity list diambil dari `(` ... `)` tepat setelah
/// `process` (token `all` maupun kurung kosong menghasilkan list kosong).
/// `start_line` = nomor baris (1-based) karakter pertama `body`.
pub(crate) fn extract_processes(body: &str, start_line: usize) -> Vec<VhdlProcess> {
    let stripped = strip_comments(body);
    let low = stripped.to_ascii_lowercase();
    let mut procs = Vec::new();
    let mut pos = 0usize;
    while let Some(p) = low[pos..].find("process") {
        let abs = pos + p;
        let before_ok = abs == 0
            || !stripped[..abs]
                .chars()
                .last()
                .map(|c| c.is_alphanumeric() || c == '_')
                .unwrap_or(false);
        let after_idx = abs + "process".len();
        let after_ok = after_idx >= stripped.len()
            || !stripped[after_idx..]
                .chars()
                .next()
                .map(|c| c.is_alphanumeric() || c == '_')
                .unwrap_or(false);
        if before_ok && after_ok {
            // Lewati kemunculan `process` yang merupakan penutup
            // (`end process`), bukan pembuka process.
            let prev_word = stripped[..abs]
                .trim_end()
                .rsplit(|c: char| !(c.is_alphanumeric() || c == '_'))
                .next();
            if prev_word == Some("end") {
                pos = after_idx;
                continue;
            }
            // Label: `label : process` — `:` tepat sebelum process.
            let label = {
                let before = &stripped[..abs];
                let mut lab = None;
                if let Some(colon) = before.rfind(':') {
                    if before[colon + 1..].trim().is_empty() {
                        let pre = before[..colon].trim_end();
                        if let Some(start) = pre.rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
                        {
                            let word = &pre[start + 1..];
                            if !word.is_empty() {
                                lab = Some(word.to_string());
                            }
                        } else if !pre.is_empty() {
                            lab = Some(pre.to_string());
                        }
                    }
                }
                lab
            };
            // Sensitivity list: setelah `process`, bila ada `(` ... `)`.
            let mut sensitivity = Vec::new();
            let rest = &stripped[after_idx..];
            if let Some(open) = rest.find('(') {
                let chars: Vec<char> = rest.chars().collect();
                let mut depth = 0i32;
                let mut cur = String::new();
                let mut i = open;
                while i < chars.len() {
                    let c = chars[i];
                    if c == '(' {
                        depth += 1;
                        if depth == 1 {
                            i += 1;
                            continue;
                        }
                    } else if c == ')' {
                        depth -= 1;
                        if depth == 0 {
                            if !cur.trim().is_empty() && cur.trim() != "all" {
                                sensitivity.push(cur.trim().to_string());
                            }
                            break;
                        }
                    } else if depth == 1 {
                        if c.is_whitespace() || c == ',' {
                            if !cur.trim().is_empty() && cur.trim() != "all" {
                                sensitivity.push(cur.trim().to_string());
                            }
                            cur.clear();
                        } else {
                            cur.push(c);
                        }
                    }
                    i += 1;
                }
            }
            let line = start_line + stripped[..abs].matches('\n').count();
            procs.push(VhdlProcess {
                label,
                sensitivity,
                line,
            });
            pos = after_idx;
        } else {
            pos = after_idx;
        }
    }
    procs
}

/// Ekstrak deklarasi `type`/`subtype` dari seluruh source (stage 10, kasar).
///
/// Mendeteksi `type <nama> is ...` dan `subtype <nama> is ...`. Jenis
/// ditentukan dari token setelah `is`: `record` -> Record, `(` -> Enum,
/// keyword `subtype` -> Subtype, lainnya -> Other. Penutup `end type`/`end
/// subtype` dilewati (guard kata sebelumnya = `end`). Komentar `--` sudah
/// dibuang oleh `tokenize`.
pub(crate) fn extract_types(src: &str) -> Vec<VhdlTypeDecl> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            let lw = w.to_ascii_lowercase();
            if lw == "type" || lw == "subtype" {
                let prev_is_end = matches!(
                    toks.get(i.wrapping_sub(1)),
                    Some((_, _, Tok::Word(pw))) if pw.eq_ignore_ascii_case("end")
                );
                if prev_is_end {
                    i += 1;
                    continue;
                }
                let name = match toks.get(i + 1) {
                    Some((_, _, Tok::Word(nx))) => nx.clone(),
                    _ => {
                        i += 1;
                        continue;
                    }
                };
                // Cari `is` setelah nama untuk menentukan jenis.
                let mut is_j = None;
                let mut j = i + 2;
                while j < n {
                    if let (_, _, Tok::Word(wj)) = &toks[j] {
                        if wj.eq_ignore_ascii_case("is") {
                            is_j = Some(j);
                            break;
                        }
                    }
                    j += 1;
                }
                let kind = if lw == "subtype" {
                    VhdlTypeKind::Subtype
                } else if let Some(k) = is_j {
                    match toks.get(k + 1) {
                        Some((_, _, Tok::Word(wk))) if wk.eq_ignore_ascii_case("record") => {
                            VhdlTypeKind::Record
                        }
                        Some((_, _, Tok::Punct('('))) => VhdlTypeKind::Enum,
                        _ => VhdlTypeKind::Other,
                    }
                } else {
                    VhdlTypeKind::Other
                };
                out.push(VhdlTypeDecl {
                    name,
                    kind,
                    line: *ln,
                });
                i += 1;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Ekstrak deklarasi `constant` dari seluruh source (stage 11, kasar).
///
/// Mendeteksi `constant <nama> : <tipe> := <nilai>;`. Tipe = word pertama
/// setelah `:`, nilai = word pertama setelah `:=`. Penutup `end constant`
/// dilewati (guard kata sebelumnya = `end`). Komentar `--` sudah dibuang
/// oleh `tokenize`.
pub(crate) fn extract_constants(src: &str) -> Vec<VhdlConstant> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            if w.eq_ignore_ascii_case("constant") {
                let prev_is_end = matches!(
                    toks.get(i.wrapping_sub(1)),
                    Some((_, _, Tok::Word(pw))) if pw.eq_ignore_ascii_case("end")
                );
                if prev_is_end {
                    i += 1;
                    continue;
                }
                let name = match toks.get(i + 1) {
                    Some((_, _, Tok::Word(nx))) => nx.clone(),
                    _ => {
                        i += 1;
                        continue;
                    }
                };
                // Tipe: word tepat setelah ':' (bukan ':' dari ':=').
                let mut type_name = String::new();
                let mut j = i + 2;
                while j + 1 < n {
                    if matches!(&toks[j].2, Tok::Punct(':')) {
                        match toks.get(j + 1) {
                            Some((_, _, Tok::Punct('='))) => {
                                // Ini ':=', bukan pemisah tipe — lanjut cari.
                            }
                            Some((_, _, Tok::Word(ty))) => {
                                type_name = ty.clone();
                                break;
                            }
                            _ => {}
                        }
                    }
                    j += 1;
                }
                // Nilai: word setelah ':='; lewati tanda kutip literal
                // (`'0'`, `"teks"`) bila ada.
                let mut value = String::new();
                let mut k = i + 2;
                while k + 1 < n {
                    if matches!(&toks[k].2, Tok::Punct(':'))
                        && matches!(toks.get(k + 1), Some((_, _, Tok::Punct('='))))
                    {
                        let mut v = k + 2;
                        if matches!(toks.get(v), Some((_, _, Tok::Punct(_)))) {
                            v += 1;
                        }
                        if let Some((_, _, Tok::Word(val))) = toks.get(v) {
                            value = val.clone();
                        }
                        break;
                    }
                    k += 1;
                }
                out.push(VhdlConstant {
                    name,
                    type_name,
                    value,
                    line: *ln,
                });
                i += 1;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Ekstrak deklarasi `alias` dari seluruh source (stage 12, kasar).
///
/// Mendeteksi `alias <nama> : <tipe> is <target>;`. Tipe = word pertama
/// setelah `:`, target = word pertama setelah `is`. Guard `end alias`
/// dilewati. Komentar `--` sudah dibuang oleh `tokenize`.
pub(crate) fn extract_aliases(src: &str) -> Vec<VhdlAlias> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            if w.eq_ignore_ascii_case("alias") {
                let prev_is_end = matches!(
                    toks.get(i.wrapping_sub(1)),
                    Some((_, _, Tok::Word(pw))) if pw.eq_ignore_ascii_case("end")
                );
                if prev_is_end {
                    i += 1;
                    continue;
                }
                let name = match toks.get(i + 1) {
                    Some((_, _, Tok::Word(nx))) => nx.clone(),
                    _ => {
                        i += 1;
                        continue;
                    }
                };
                // Tipe: word tepat setelah ':'.
                let mut type_name = String::new();
                let mut j = i + 2;
                while j + 1 < n {
                    if matches!(&toks[j].2, Tok::Punct(':'))
                        && !matches!(toks.get(j + 1), Some((_, _, Tok::Punct('='))))
                    {
                        if let Some((_, _, Tok::Word(ty))) = toks.get(j + 1) {
                            type_name = ty.clone();
                        }
                        break;
                    }
                    j += 1;
                }
                // Target: word setelah keyword `is`.
                let mut target = String::new();
                let mut k = i + 2;
                while k + 1 < n {
                    if let Some((_, _, Tok::Word(kw))) = toks.get(k) {
                        if kw.eq_ignore_ascii_case("is") {
                            if let Some((_, _, Tok::Word(tg))) = toks.get(k + 1) {
                                target = tg.clone();
                            }
                            break;
                        }
                    }
                    k += 1;
                }
                out.push(VhdlAlias {
                    name,
                    type_name,
                    target,
                    line: *ln,
                });
                i += 1;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Ekstrak deklarasi `configuration` dari seluruh source (stage 13, kasar).
///
/// Mendeteksi `configuration <nama> of <entitas> is ... end configuration [nama];`.
/// Nama = word setelah `configuration`, entitas = word setelah `of`.
/// Penutup `end configuration` dilewati (guard kata sebelumnya = `end`).
/// Komentar `--` sudah dibuang oleh `tokenize`.
pub(crate) fn extract_configuration(src: &str) -> Vec<VhdlConfiguration> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            if w.eq_ignore_ascii_case("configuration") {
                let prev_is_end = matches!(
                    toks.get(i.wrapping_sub(1)),
                    Some((_, _, Tok::Word(pw))) if pw.eq_ignore_ascii_case("end")
                );
                if prev_is_end {
                    i += 1;
                    continue;
                }
                let name = match toks.get(i + 1) {
                    Some((_, _, Tok::Word(nx))) => nx.clone(),
                    _ => {
                        i += 1;
                        continue;
                    }
                };
                // Entitas: word tepat setelah kata kunci `of`.
                let mut entity = String::new();
                let mut j = i + 2;
                while j + 1 < n {
                    if let Some((_, _, Tok::Word(kw))) = toks.get(j) {
                        if kw.eq_ignore_ascii_case("of") {
                            if let Some((_, _, Tok::Word(ent))) = toks.get(j + 1) {
                                entity = ent.clone();
                            }
                            break;
                        }
                    }
                    j += 1;
                }
                out.push(VhdlConfiguration {
                    name,
                    entity,
                    line: *ln,
                });
                i += 1;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Ekstrak deklarasi `variable` dari seluruh source (stage 14, kasar).
///
/// Mendeteksi `variable <nama> : <tipe> [:= <nilai>];`. Tipe = word pertama
/// setelah `:`, nilai = word pertama setelah `:=` bila ada. Guard `end
/// variable` tidak relevan (variable tak punya penutup `end`), namun keyword
/// `variable` di dalam kata lain tidak terdeteksi karena boundary kata.
/// Komentar `--` sudah dibuang oleh `tokenize`.
pub(crate) fn extract_variable(src: &str) -> Vec<VhdlVariable> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            if w.eq_ignore_ascii_case("variable") {
                let name = match toks.get(i + 1) {
                    Some((_, _, Tok::Word(nx))) => nx.clone(),
                    _ => {
                        i += 1;
                        continue;
                    }
                };
                // Tipe: word tepat setelah ':' (lewati ':' dari ':=').
                let mut type_name = String::new();
                let mut value = String::new();
                let mut j = i + 2;
                while j + 1 < n {
                    if matches!(&toks[j].2, Tok::Punct(':')) {
                        if let Some((_, _, Tok::Word(ty))) = toks.get(j + 1) {
                            type_name = ty.clone();
                        }
                        break;
                    }
                    j += 1;
                }
                // Nilai opsional: word setelah ':='. Hentikan di ';' (akhir
                // deklarasi) agar tidak menangkap ':= deklarasi berikutnya.
                let mut k = i + 2;
                while k + 1 < n {
                    if matches!(&toks[k].2, Tok::Punct(';')) {
                        break;
                    }
                    if matches!(&toks[k].2, Tok::Punct(':'))
                        && matches!(toks.get(k + 1), Some((_, _, Tok::Punct('='))))
                    {
                        let mut v = k + 2;
                        if matches!(toks.get(v), Some((_, _, Tok::Punct(_)))) {
                            v += 1;
                        }
                        if let Some((_, _, Tok::Word(val))) = toks.get(v) {
                            value = val.clone();
                        }
                        break;
                    }
                    k += 1;
                }
                out.push(VhdlVariable {
                    name,
                    type_name,
                    value,
                    line: *ln,
                });
                i += 1;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Ekstrak deklarasi `file` dari seluruh source (stage 15, kasar).
///
/// Mendeteksi `file <nama> : <tipe_file> [is <path>];`. Nama = word pertama
/// setelah `file`, tipe = word pertama setelah `:`, path = word pertama
/// setelah `is` bila ada. Hentikan di `;` agar tidak menangkap deklarasi
/// berikutnya. Komentar `--` sudah dibuang oleh `tokenize`.
pub(crate) fn extract_file(src: &str) -> Vec<VhdlFile> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            if w.eq_ignore_ascii_case("file") {
                let name = match toks.get(i + 1) {
                    Some((_, _, Tok::Word(nx))) => nx.clone(),
                    _ => {
                        i += 1;
                        continue;
                    }
                };
                let mut type_name = String::new();
                let mut path = String::new();
                let mut j = i + 2;
                while j + 1 < n {
                    if matches!(&toks[j].2, Tok::Punct(':')) {
                        if let Some((_, _, Tok::Word(ty))) = toks.get(j + 1) {
                            type_name = ty.clone();
                        }
                        break;
                    }
                    j += 1;
                }
                // Path opsional: word setelah 'is', berhenti di ';'.
                let mut k = i + 2;
                while k + 1 < n {
                    if matches!(&toks[k].2, Tok::Punct(';')) {
                        break;
                    }
                    if let Some((_, _, Tok::Word(kw))) = toks.get(k) {
                        if kw.eq_ignore_ascii_case("is") {
                            // Path boleh berupa string literal ("x") — lewati
                            // tanda kutip lalu ambil word isinya.
                            if let Some((_, _, Tok::Word(pt))) = toks.get(k + 1) {
                                path = pt.clone();
                            } else if let Some((_, _, Tok::Punct(_))) = toks.get(k + 1) {
                                if let Some((_, _, Tok::Word(pt))) = toks.get(k + 2) {
                                    path = pt.clone();
                                }
                            }
                            break;
                        }
                    }
                    k += 1;
                }
                out.push(VhdlFile {
                    name,
                    type_name,
                    path,
                    line: *ln,
                });
                i += 1;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Ekstrak deklarasi `attribute` dari seluruh source (stage 16, kasar).
///
/// Mendeteksi `attribute <nama> : <tipe> [of <objek> is <nilai>];`. Nama =
/// word pertama setelah `attribute`, tipe = word pertama setelah `:`.
/// Hentikan di `;` agar tidak menangkap deklarasi berikutnya. Komentar
/// `--` sudah dibuang oleh `tokenize`.
pub(crate) fn extract_attribute(src: &str) -> Vec<VhdlAttribute> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            if w.eq_ignore_ascii_case("attribute") {
                let name = match toks.get(i + 1) {
                    Some((_, _, Tok::Word(nx))) => nx.clone(),
                    _ => {
                        i += 1;
                        continue;
                    }
                };
                let mut type_name = String::new();
                // Cari ':' pertama setelah nama; word sesudahnya = tipe.
                let mut j = i + 2;
                while j + 1 < n {
                    if matches!(&toks[j].2, Tok::Punct(':')) {
                        if let Some((_, _, Tok::Word(ty))) = toks.get(j + 1) {
                            type_name = ty.clone();
                        }
                        break;
                    }
                    if matches!(&toks[j].2, Tok::Punct(';')) {
                        break;
                    }
                    j += 1;
                }
                out.push(VhdlAttribute {
                    name,
                    type_name,
                    line: *ln,
                });
                i += 1;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Ekstrak deklarasi `group template` dari seluruh source (stage 17, kasar).
///
/// Mendeteksi `group <nama> : <tipe_grup> is (daftar);`. Nama = word pertama
/// setelah `group`, tipe = word pertama setelah `:`. Hentikan di `;` agar
/// tidak menangkap deklarasi berikutnya. Komentar `--` sudah dibuang oleh
/// `tokenize`.
pub(crate) fn extract_group(src: &str) -> Vec<VhdlGroup> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            if w.eq_ignore_ascii_case("group") {
                let name = match toks.get(i + 1) {
                    Some((_, _, Tok::Word(nx))) => nx.clone(),
                    _ => {
                        i += 1;
                        continue;
                    }
                };
                let mut type_name = String::new();
                // Cari ':' pertama setelah nama; word sesudahnya = tipe grup.
                let mut j = i + 2;
                while j + 1 < n {
                    if matches!(&toks[j].2, Tok::Punct(':')) {
                        if let Some((_, _, Tok::Word(ty))) = toks.get(j + 1) {
                            type_name = ty.clone();
                        }
                        break;
                    }
                    if matches!(&toks[j].2, Tok::Punct(';')) {
                        break;
                    }
                    j += 1;
                }
                out.push(VhdlGroup {
                    name,
                    type_name,
                    line: *ln,
                });
                i += 1;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Ekstrak instansi komponen dari seluruh source (stage 18, kasar).
///
/// Mendeteksi `<label> : <nama_komponen> port map (...);`. Label = word
/// pertama, nama komponen = word pertama setelah `:`, kedua kata setelah
/// label harus `port` lalu `map`. Hentikan scan per instansi di `;`.
/// Komentar `--` sudah dibuang oleh `tokenize`.
pub(crate) fn extract_component_inst(src: &str) -> Vec<VhdlComponentInst> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 4 < n {
        let (ln, _, label_tok) = &toks[i];
        let Tok::Word(label) = label_tok else {
            i += 1;
            continue;
        };
        if matches!(&toks[i + 1].2, Tok::Punct(':')) {
            if let Tok::Word(name) = &toks[i + 2].2 {
                if let Tok::Word(kw) = &toks[i + 3].2 {
                    if kw.eq_ignore_ascii_case("port") {
                        if let Tok::Word(kw2) = &toks[i + 4].2 {
                            if kw2.eq_ignore_ascii_case("map") {
                                out.push(VhdlComponentInst {
                                    label: label.clone(),
                                    name: name.clone(),
                                    line: *ln,
                                });
                                i += 5;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// Ekstrak blok VHDL dari seluruh source (stage 19, kasar).
///
/// Mendeteksi `<label> : block (...)`. Label = word pertama sebelum
/// `: block`. Baris = nomor baris kata kunci `block`. Komentar `--`
/// sudah dibuang oleh `tokenize`.
pub(crate) fn extract_block(src: &str) -> Vec<VhdlBlock> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 2 < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(label) = t {
            if matches!(&toks[i + 1].2, Tok::Punct(':')) {
                if let Tok::Word(kw) = &toks[i + 2].2 {
                    if kw.eq_ignore_ascii_case("block") {
                        out.push(VhdlBlock {
                            label: label.clone(),
                            line: *ln,
                        });
                        i += 3;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// Ekstrak pernyataan `assert` dari seluruh source (stage 20, kasar).
///
/// Mendeteksi `assert <kondisi> ... ;`. Hanya baris dicatat (kondisi dan
/// pesan tidak di-parse dalam stub ini). Hentikan scan per pernyataan di
/// `;`. Komentar `--` sudah dibuang oleh `tokenize`.
pub(crate) fn extract_assert(src: &str) -> Vec<VhdlAssert> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            if w.eq_ignore_ascii_case("assert") {
                out.push(VhdlAssert { line: *ln });
                let mut j = i + 1;
                while j < n {
                    if matches!(&toks[j].2, Tok::Punct(';')) {
                        break;
                    }
                    j += 1;
                }
                i = j;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Ekstrak pernyataan `report` dari seluruh source (stage 21, kasar).
///
/// Mendeteksi `report <pesan> severity <level>;`. Hanya baris dicatat.
/// Hentikan scan per pernyataan di `;`. Komentar `--` sudah dibuang oleh
/// `tokenize`.
pub(crate) fn extract_report(src: &str) -> Vec<VhdlReport> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            if w.eq_ignore_ascii_case("report") {
                out.push(VhdlReport { line: *ln });
                let mut j = i + 1;
                while j < n {
                    if matches!(&toks[j].2, Tok::Punct(';')) {
                        break;
                    }
                    j += 1;
                }
                i = j;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Ekstrak pernyataan `wait` dari seluruh source (stage 22, kasar).
///
/// Mendeteksi `wait;` / `wait on <sinyal>;` / `wait until <kondisi>;`.
/// Hanya baris dicatat. Hentikan scan per pernyataan di `;`. Komentar `--`
/// sudah dibuang oleh `tokenize`.
pub(crate) fn extract_wait(src: &str) -> Vec<VhdlWait> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            if w.eq_ignore_ascii_case("wait") {
                out.push(VhdlWait { line: *ln });
                let mut j = i + 1;
                while j < n {
                    if matches!(&toks[j].2, Tok::Punct(';')) {
                        break;
                    }
                    j += 1;
                }
                i = j;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Ekstrak penetapan sinyal konkuren VHDL dari seluruh source (stage 23, kasar).
///
/// Mendeteksi operator `<=` (token `+` `=` bersebelahan). Hanya baris dicatat;
/// sinial dan ekspresi tidak di-parse dalam stub ini. Lewati satu token setelah
/// `<=` agar tidak dihitung dua kali.
pub(crate) fn extract_concurrent_assign(src: &str) -> Vec<VhdlConcurrentAssign> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 1 < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Punct('<') = t {
            if let Tok::Punct('=') = &toks[i + 1].2 {
                out.push(VhdlConcurrentAssign { line: *ln });
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Ekstrak generate statement VHDL dari seluruh source (stage 24, kasar).
///
/// Mendeteksi `[<label> :] generate ... end generate [label];`. Label diambil
/// dari kata sebelum `:` tepat sebelum `generate`; bila tidak ada label,
/// None. Hanya baris dicatat. Komentar `--` sudah dibuang oleh `tokenize`.
pub(crate) fn extract_generate(src: &str) -> Vec<VhdlGenerate> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            if w.eq_ignore_ascii_case("generate") {
                // Lewati `end generate` (kata sebelumnya = `end`).
                if i >= 1 {
                    if let Tok::Word(pw) = &toks[i - 1].2 {
                        if pw.eq_ignore_ascii_case("end") {
                            i += 1;
                            continue;
                        }
                    }
                }
                let mut label = None;
                if i >= 2 {
                    if let Tok::Word(lb) = &toks[i - 2].2 {
                        if matches!(&toks[i - 1].2, Tok::Punct(':')) {
                            label = Some(lb.clone());
                        }
                    }
                }
                out.push(VhdlGenerate { label, line: *ln });
            }
        }
        i += 1;
    }
    out
}

/// Ekstrak pernyataan `null` VHDL dari seluruh source (stage 25, kasar).
///
/// Mendeteksi `null;` (kata `null` diikuti `;`). Hanya baris dicatat.
/// Komentar `--` sudah dibuang oleh `tokenize`.
pub(crate) fn extract_null_stmt(src: &str) -> Vec<VhdlNullStmt> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 1 < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            if w.eq_ignore_ascii_case("null") && matches!(&toks[i + 1].2, Tok::Punct(';')) {
                out.push(VhdlNullStmt { line: *ln });
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Ekstrak pernyataan `if` VHDL dari seluruh source (stage 26, kasar).
///
/// Mendeteksi kata kunci `if` (lewati `end if` di mana kata sebelumnya
/// = `end`). Hanya baris dicatat; kondisi dan badan tidak di-parse dalam
/// stub ini. Komentar `--` sudah dibuang oleh `tokenize`.
pub(crate) fn extract_if_stmt(src: &str) -> Vec<VhdlIfStmt> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            if w.eq_ignore_ascii_case("if") {
                // Lewati `end if`.
                if i >= 1 {
                    if let Tok::Word(pw) = &toks[i - 1].2 {
                        if pw.eq_ignore_ascii_case("end") {
                            i += 1;
                            continue;
                        }
                    }
                }
                out.push(VhdlIfStmt { line: *ln });
            }
        }
        i += 1;
    }
    out
}

/// Ekstrak pernyataan `case` VHDL dari seluruh source (stage 27, kasar).
///
/// Mendeteksi kata kunci `case` (lewati `end case` di mana kata sebelumnya
/// = `end`). Hanya baris dicatat; ekspresi dan pilihan tidak di-parse dalam
/// stub ini. Komentar `--` sudah dibuang oleh `tokenize`.
pub(crate) fn extract_case_stmt(src: &str) -> Vec<VhdlCaseStmt> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            if w.eq_ignore_ascii_case("case") {
                // Lewati `end case`.
                if i >= 1 {
                    if let Tok::Word(pw) = &toks[i - 1].2 {
                        if pw.eq_ignore_ascii_case("end") {
                            i += 1;
                            continue;
                        }
                    }
                }
                out.push(VhdlCaseStmt { line: *ln });
            }
        }
        i += 1;
    }
    out
}

/// Ekstrak pernyataan `loop` VHDL dari seluruh source (stage 28, kasar).
///
/// Mendeteksi kata kunci `loop` (lewati `end loop` di mana kata sebelumnya
/// = `end`). Hanya baris dicatat; kondisi dan badan tidak di-parse dalam
/// stub ini. Komentar `--` sudah dibuang oleh `tokenize`.
pub(crate) fn extract_loop_stmt(src: &str) -> Vec<VhdlLoopStmt> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            if w.eq_ignore_ascii_case("loop") {
                // Lewati `end loop`.
                if i >= 1 {
                    if let Tok::Word(pw) = &toks[i - 1].2 {
                        if pw.eq_ignore_ascii_case("end") {
                            i += 1;
                            continue;
                        }
                    }
                }
                out.push(VhdlLoopStmt { line: *ln });
            }
        }
        i += 1;
    }
    out
}

/// Ekstrak pernyataan `exit`/`next` VHDL dari seluruh source (stage 29, kasar).
///
/// Mendeteksi kata kunci `exit` atau `next` (lewati `end exit` tidak relevan
/// karena `exit`/`next` tidak punya penutup `end`). Hanya baris dicatat;
/// label dan kondisi setelahnya tidak di-parse dalam stub ini. Komentar
/// `--` sudah dibuang oleh `tokenize`.
pub(crate) fn extract_exit_stmt(src: &str) -> Vec<VhdlExitStmt> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            let lw = w.to_ascii_lowercase();
            if lw == "exit" || lw == "next" {
                // Jika ada `when`, lewati hingga `;` agar tidak terlambat;
                // namun hanya baris dicatat, jadi cukup catat dan lanjut.
                out.push(VhdlExitStmt { line: *ln });
            }
        }
        i += 1;
    }
    out
}

/// Ekstrak pernyataan `return` VHDL dari seluruh source (stage 30, kasar).
///
/// Mendeteksi kata kunci `return`. Hanya baris dicatat; ekspresi
/// setelahnya tidak di-parse dalam stub ini. Komentar `--` sudah dibuang
/// oleh `tokenize`.
pub(crate) fn extract_return_stmt(src: &str) -> Vec<VhdlReturnStmt> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            if w.eq_ignore_ascii_case("return") {
                out.push(VhdlReturnStmt { line: *ln });
            }
        }
        i += 1;
    }
    out
}

/// Ekstrak penetapan variabel VHDL dari seluruh source (stage 31, kasar).
///
/// Mendeteksi operator `:=` (dua token `:` dan `=` bersebelahan).
/// Hanya baris dicatat; nama variabel dan ekspresi tidak di-parse dalam
/// stub ini. Komentar `--` sudah dibuang oleh `tokenize`.
pub(crate) fn extract_variable_assign(src: &str) -> Vec<VhdlVariableAssign> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 1 < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Punct(':') = t {
            if let Tok::Punct('=') = &toks[i + 1].2 {
                out.push(VhdlVariableAssign { line: *ln });
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Buang komentar baris `--` dari sebuah teks.
pub(crate) fn strip_comments(s: &str) -> String {
    let ch: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(ch.len());
    let mut i = 0;
    while i < ch.len() {
        if ch[i] == '-' && i + 1 < ch.len() && ch[i + 1] == '-' {
            while i < ch.len() && ch[i] != '\n' {
                i += 1;
            }
            continue;
        }
        out.push(ch[i]);
        i += 1;
    }
    out
}
