use super::*;

impl Parser {
    pub(crate) fn parse_type_expr(&mut self) -> Result<DataType, SimError> {
        let (dt, _range) = self.parse_type_expr_with_range()?;
        Ok(dt)
    }

    /// Sama seperti `parse_type_expr`, tapi range packed PERTAMA (`logic [7:0]`)
    /// dikembalikan (bukan dibuang) — dipakai default `parameter type T`.
    /// `DataType` tidak punya variant range, jadi range hidup di `ParamDecl.range`.
    /// Range lanjutan (`[a:b][c:d]`) tetap dibuang (perilaku lama).
    pub(crate) fn parse_type_expr_with_range(
        &mut self,
    ) -> Result<(DataType, Option<(Expr, Expr)>), SimError> {
        // `virtual <iface_type>` — tipe virtual interface (param class UVM,
        // mis. `uvm_config_db#(virtual alert_esc_if)::get(...)`). Marker
        // `virtual` dibuang; tipe interface diterjemahkan sbg UserDefined.
        if self.peek() == &Token::Virtual {
            self.advance();
            if let Token::Ident(name) = self.peek() {
                let name = *name;
                self.advance();
                // Type virtual interface parametrik: `virtual force_if#(.P(1),...)`
                // (param class UVM, mis. `uvm_config_db#(virtual force_if#(...))`).
                // Parametrik dibuang — tipe dipetakan ke UserDefined.
                if self.peek() == &Token::Hash {
                    let _ = self.parse_param_block()?;
                }
                return Ok((DataType::UserDefined(name), None));
            }
            return Err(self.err_with_code(
                DiagCode::ExpectedToken,
                "expected interface type after virtual",
            ));
        }
        let dt = match self.peek() {
            Token::Struct => {
                self.advance();
                if matches!(self.peek(), Token::Ident(s) if s == "packed") {
                    self.advance();
                }
                DataType::StructType {
                    members: self.parse_struct_body()?,
                }
            }
            Token::Union => {
                self.advance();
                if matches!(self.peek(), Token::Ident(s) if s == "packed") {
                    self.advance();
                }
                DataType::UnionType {
                    members: self.parse_struct_body()?,
                }
            }
            Token::Bit => {
                self.advance();
                DataType::Bit
            }
            Token::Logic => {
                self.advance();
                DataType::Logic
            }
            Token::Int => {
                self.advance();
                DataType::Int
            }
            Token::Integer => {
                self.advance();
                DataType::Integer
            }
            Token::Byte => {
                self.advance();
                DataType::Byte
            }
            Token::Shortint => {
                self.advance();
                DataType::Shortint
            }
            Token::Longint => {
                self.advance();
                DataType::Longint
            }
            Token::Time => {
                self.advance();
                DataType::Time
            }
            Token::Reg => {
                self.advance();
                DataType::Logic
            }
            Token::Real => {
                self.advance();
                DataType::Real
            }
            Token::RealTime => {
                self.advance();
                DataType::Realtime
            }
            Token::String => {
                self.advance();
                DataType::String
            }
            Token::Ident(_) => {
                // PARSER-10: user-defined type, possibly scoped (pkg::type_name)
                let name = self.expect_ident()?;
                if self.peek() == &Token::Scope {
                    self.advance(); // ::
                    let _inner = self.expect_ident()?;
                    DataType::UserDefined(_inner)
                } else {
                    // Type parametrik `force_if#(.P(1),...)` — param dibuang,
                    // tipe dipetakan ke UserDefined (mis. `#(virtual x_if#(...))`).
                    if self.peek() == &Token::Hash {
                        let _ = self.parse_param_block()?;
                    }
                    DataType::UserDefined(name)
                }
            }
            _ => return Err(self.err_with_code(DiagCode::ExpectedToken, "expected type")),
        };
        // `.T ( logic [7:0] )` — arg type-param dgn packed range
        // (axi_cdc_dst.sv cva6: `logic [$bits(aw_chan_t)-1:0]`). DataType
        // tidak punya variant range — range PERTAMA dikembalikan ke pemanggil
        // (lebar default `parameter type`), sisanya dibuang seperti discards
        // parametrik `#(...)` di atas. Elaborator pakai range utk lebar
        // (WR0102 bila salah). Stopgap korpus, bukan semantik penuh.
        let mut first_range: Option<(Expr, Expr)> = None;
        if self.peek() == &Token::LBrack {
            if let Some(er) = self.parse_range()? {
                first_range = Some((er.msb, er.lsb));
            }
            while self.peek() == &Token::LBrack {
                let _ = self.parse_range()?;
            }
        }
        let base = if self.peek() == &Token::Signed {
            self.advance();
            DataType::Signed(Box::new(dt))
        } else if self.peek() == &Token::Unsigned {
            // `int unsigned` — unsigned = default, no-op.
            self.advance();
            dt
        } else {
            dt
        };
        Ok((base, first_range))
    }

    pub(crate) fn parse_param_list(&mut self, params: &mut Vec<ParamDecl>) -> Result<(), SimError> {
        let mut is_localparam = false;
        loop {
            match self.peek() {
                Token::Param | Token::Parameter => {
                    is_localparam = false;
                    self.advance();
                }
                Token::LocalParam => {
                    is_localparam = true;
                    self.advance();
                }
                _ => {}
            }

            // Skip optional type keyword (integer, int, reg, logic, bit, string, ...).
            // `signed`/`unsigned` di sini adalah MODIFIER (dikonsumsi di bawah,
            // bukan bagian list) agar `parameter signed int W` tidak salah-
            // parse: dulu `signed` dikonsumsi sbg "tipe" lalu `int` dianggap
            // NAMA → E1002 'expected RParen, found SW' (probe p18).
            let mut lead_sign: Option<bool> = None;
            if matches!(self.peek(), Token::Signed | Token::Unsigned) {
                lead_sign = Some(self.peek() == &Token::Signed);
                self.advance();
            }
            let mut type_ident = None;
            // ELAB-13 (6)/(13): rekam tipe keyword header ke `dtype` (dulu
            // dibuang). Tanpa ini `parameter int P` ber-dtype None sehingga
            // lebar override instance salah menyempitkannya (int harus tetap
            // 32 bit). `int`/`integer` hasilnya sama (32), tapi `byte`/
            // `shortint`/`logic` kini benar (8/16/1) bukan lebar literal default.
            let mut dtype: Option<DataType> = None;
            match self.peek() {
                Token::Integer => {
                    self.advance();
                    dtype = Some(DataType::Integer);
                }
                Token::Int => {
                    self.advance();
                    dtype = Some(DataType::Int);
                }
                Token::Reg | Token::Logic => {
                    self.advance();
                    dtype = Some(DataType::Logic);
                }
                Token::Bit => {
                    self.advance();
                    dtype = Some(DataType::Bit);
                }
                Token::Byte => {
                    self.advance();
                    dtype = Some(DataType::Byte);
                }
                Token::Shortint => {
                    self.advance();
                    dtype = Some(DataType::Shortint);
                }
                Token::Longint => {
                    self.advance();
                    dtype = Some(DataType::Longint);
                }
                Token::Time => {
                    self.advance();
                    dtype = Some(DataType::Time);
                }
                Token::String | Token::Real | Token::RealTime => {
                    self.advance();
                }
                Token::Ident(_)
                    if matches!(
                        self.peek_ahead(1),
                        Token::Ident(_) | Token::LBrack | Token::Scope
                    ) =>
                {
                    // User-defined type: ident followed by name, range, or ::
                    if let Token::Ident(s) = self.peek() {
                        type_ident = Some(*s);
                        self.advance();
                        // Handle scoped type: pkg::type
                        if self.peek() == &Token::Scope {
                            self.advance();
                            let _ = self.expect_ident();
                        }
                    }
                }
                _ => {}
            }

            // Modifier signed/unsigned SETELAH tipe (`int signed`, `logic unsigned`).
            let mut trail_sign: Option<bool> = None;
            if self.peek() == &Token::Signed {
                self.advance();
                trail_sign = Some(true);
            }
            if self.peek() == &Token::Unsigned {
                self.advance();
                trail_sign = Some(false);
            }

            // Parse optional range(s): [msb:lsb] or [msb:lsb][msb:lsb]...
            let mut range = None;
            if self.peek() == &Token::LBrack {
                self.advance();
                let msb = self.parse_expr(0)?;
                self.expect(Token::Colon)?;
                let lsb = self.parse_expr(0)?;
                self.expect(Token::RBrack)?;
                range = Some((msb, lsb));
                // Skip additional packed dimensions [a:b] (used in packed arrays like logic [3:0][1:0])
                while self.peek() == &Token::LBrack {
                    self.advance();
                    self.parse_expr(0)?;
                    self.expect(Token::Colon)?;
                    self.parse_expr(0)?;
                    self.expect(Token::RBrack)?;
                }
            }

            let tok = self.peek().clone();
            match tok {
                Token::Ident(_) | Token::Int | Token::Integer | Token::Type | Token::LBrack => {}
                _ => break,
            }

            let is_type_param = self.peek() == &Token::Type;
            if is_type_param {
                self.advance(); // consume 'type'
            }

            let name_tok = self.peek().clone();
            let name = match &name_tok {
                Token::Ident(s) => {
                    self.advance();
                    s.as_str().to_string()
                }
                Token::Int => {
                    self.advance();
                    "int".to_string()
                }
                Token::Integer => {
                    self.advance();
                    "integer".to_string()
                }
                _ => break,
            };

            // Type param dari header (module m #(parameter type T = int))
            // juga harus terdaftar agar `T x;` di body diparse sebagai deklarasi.
            if is_type_param {
                self.module_type_params.insert(Symbol::intern(&name));
            }

            // ELAB-13 (11): tanda pada param TANPA tipe eksplisit disimpan
            // terpisah (bukan Signed(Int)) agar lebar mengikuti nilai default.
            let mut implicit_sign: Option<bool> = None;
            if self.peek() == &Token::Signed {
                self.advance();
                implicit_sign = Some(true);
            }
            if self.peek() == &Token::Unsigned {
                self.advance();
                implicit_sign = Some(false);
            }

            // Skip unpacked array dimension(s) after name:
            // name [N] atau name [msb:lsb] (multi-dimensi diperbolehkan)
            while self.peek() == &Token::LBrack {
                self.advance(); // [
                let _ = self.parse_expr(0);
                if self.peek() == &Token::Colon {
                    self.advance();
                    let _ = self.parse_expr(0);
                }
                self.expect(Token::RBrack)?;
            }

            // Type default untuk `parameter type T = <type>` (mis. `T = int`,
            // `T = logic`). Dipakai elaborator untuk menghitung lebar deklarasi
            // `T x;` (int→32, logic→1, byte→8, dst) — sebelumnya selalu None
            // sehingga `T x;` jatuh ke fallback lebar 1.
            let mut type_default: Option<DataType> = None;
            let default = if self.peek() == &Token::BlockingAssign {
                self.advance();
                if is_type_param {
                    // Default type expression: logic [7:0], bit, int, dsb.
                    // Range packed (`[7:0]`) disimpan ke `ParamDecl.range`
                    // (field yang sama utk `parameter [7:0] W`) agar elaborator
                    // menghitung lebar `T` dari range — bukan fallback 1-bit.
                    // `parse_type_expr` biasa MEMBUANG range, jadi pakai varian
                    // yang mengembalikannya.
                    let (td, td_range) = self.parse_type_expr_with_range()?;
                    type_default = Some(td);
                    if range.is_none() {
                        range = td_range;
                    }
                    // For MVP, store dummy expression; width resolved in elaborator
                    Some(Expr::Value(Value::Decimal(0)))
                } else {
                    Some(self.parse_expr(0)?)
                }
            } else {
                None
            };

            // Use type_ident as UserDefined dtype if set. Tipe keyword
            // eksplisit di jalur header ini masih dibuang (ELAB-13 butir (6)).
            let resolved_dtype =
                dtype.or_else(|| type_ident.as_ref().map(|t| DataType::UserDefined(*t)));
            // Terapkan modifier signed/unsigned (lead/trail). Tipe keyword di
            // header masih dibuang (butir (6)), jadi `signed` hanya bisa
            // menjadi `implicit_sign` atau membungkus dtype user-defined.
            // `unsigned` tidak butuh pembungkus: signedness dtype
            // user-defined sudah false (`is_signed_type`).
            let resolved_dtype = match (resolved_dtype, lead_sign.or(trail_sign)) {
                (None, Some(sig)) => {
                    implicit_sign = Some(sig);
                    None
                }
                (Some(dt), Some(true)) => Some(DataType::Signed(Box::new(dt))),
                (Some(dt), Some(false)) => {
                    // DataType tak punya varian unsigned — catat di implicit_sign.
                    implicit_sign = Some(false);
                    Some(dt)
                }
                (dt, _) => dt,
            };

            params.push(ParamDecl {
                name: Symbol::intern(&name),
                dtype: resolved_dtype,
                range,
                default,
                is_localparam,
                is_type_param,
                type_default,
                implicit_sign,
            });

            if self.peek() == &Token::Comma {
                self.advance();
            } else {
                break;
            }
        }
        Ok(())
    }

    pub(crate) fn parse_range(&mut self) -> Result<Option<ExprRange>, SimError> {
        self.expect(Token::LBrack)?;
        let msb = self.parse_expr(0)?;
        if self.peek() != &Token::Colon {
            // `[N]` — size-only, bukan `[msb:lsb]`. Normalkan ke `[N-1:0]`.
            self.expect(Token::RBrack)?;
            return Ok(Some(ExprRange {
                msb: Expr::BinaryOp {
                    op: BinaryOp::Sub,
                    lhs: Box::new(msb),
                    rhs: Box::new(Expr::Value(Value::Decimal(1))),
                },
                lsb: Expr::Value(Value::Decimal(0)),
            }));
        }
        self.expect(Token::Colon)?;
        let lsb = self.parse_expr(0)?;
        self.expect(Token::RBrack)?;
        Ok(Some(ExprRange { msb, lsb }))
    }

    /// Skip packed dimensions tambahan `[msb:lsb][msb:lsb]...` setelah range pertama.
    /// Dipakai di typedef agar `typedef logic [W-1:0][N-1:0] name;` tidak gagal parse.
    pub(crate) fn skip_extra_packed_dims(&mut self) -> Result<(), SimError> {
        let _ = self.parse_extra_packed_dims()?;
        Ok(())
    }

    /// Consume UNPACKED dimensions setelah nama typedef — `[]` (dynamic),
    /// `[$]` / `[$:N]` (queue), `[type_t]` / `[type_t:type_t]` (associative),
    /// `[N]` (fixed unpacked). Bentuk `typedef logic state_t[];`,
    /// `typedef logic [7:0] fq_t[$];`, `typedef data_t mem_t[addr_t];`
    /// (umum di DV OpenTitan). Isi bracket dilewati balance-aware terhadap
    /// bracket bersarang dan kurung ekspresi.
    /// Konsumsi dimensi unpacked SETELAH nama typedef (`[]`, `[$]`, `[type]`,
    /// `[N]`) dan kembalikan `(is_queue, is_dynamic)`: `[$]`/`[$:N]` → queue,
    /// `[]` → dynamic array. Sebelumnya bentuk queue/dynamic dibuang tanpa
    /// jejak sehingga `typedef logic [7:0] Q [$];` + `Q x;` dianggap skalar.
    pub(crate) fn skip_typedef_unpacked_dims(&mut self) -> Result<(bool, bool), SimError> {
        let mut is_queue = false;
        let mut is_dynamic = false;
        while self.peek() == &Token::LBrack {
            let first = self.peek_ahead(1).clone();
            if first == Token::Dollar {
                is_queue = true;
            } else if first == Token::RBrack {
                is_dynamic = true;
            }
            let mut depth: i64 = 0;
            loop {
                match self.peek() {
                    Token::Eof => {
                        return Err(self.err_with_code(
                            DiagCode::ExpectedToken,
                            "unexpected EOF in typedef unpacked dimension",
                        ))
                    }
                    Token::LBrack => {
                        depth += 1;
                        self.advance();
                    }
                    Token::RBrack => {
                        depth -= 1;
                        self.advance();
                        if depth <= 0 {
                            break;
                        }
                    }
                    _ => {
                        self.advance();
                    }
                }
            }
        }
        Ok((is_queue, is_dynamic))
    }

    /// Parse packed dimensions tambahan `[msb:lsb][msb:lsb]...` setelah range
    /// pertama dan kumpulkan sebagai `Vec<ExprRange>` — dipakai di `parse_typedef`
    /// agar width typedef multidimensi (`[4:0][4:0][W-1:0]`) bisa dihitung penuh.
    pub(crate) fn parse_extra_packed_dims(&mut self) -> Result<Vec<ExprRange>, SimError> {
        let mut dims = Vec::new();
        while self.peek() == &Token::LBrack {
            if self.peek_is_packed_dim() {
                if let Some(r) = self.parse_range()? {
                    dims.push(r);
                }
            } else {
                // Posisi ini adalah packed_dimension (SEBELUM nama variabel),
                // dan LRM 1800 §7.2.1 hanya mengizinkan `constant_range`
                // bertanda `[msb:lsb]`. Bentuk `[N]` / `[$]` / `[int]` di
                // sini adalah dimension UNPACKED yang salah tempat, bukan
                // packed. Sebelumnya bentuk itu "konsumsi dan buang" — hasil
                // diam-diam: lebar salah / tipu yang tak ketahuan (silent
                // miscompilation). Sekarang ditolak eksplisit; penulisan
                // yang benar menaruh dimension unpacked SETELAH nama:
                // `logic [7:0] m [0:3]`, bukan `logic [7:0] [3] m`.
                return Err(self.err(
                    "dimensi unpacked harus SETELAH nama variabel (LRM 1800 §7.3). \
                     contoh: 'logic [7:0] m [0:3]' — bukan 'logic [7:0] [3] m'",
                ));
            }
        }
        Ok(dims)
    }

    /// True jika token saat ini adalah packed dimension `[msb:lsb]` (bukan
    /// unpacked `[N]`, dynamic `[$]`, atau associative `[int]`).
    pub(crate) fn peek_is_packed_dim(&self) -> bool {
        if self.peek() != &Token::LBrack {
            return false;
        }
        let mut depth = 0usize;
        let mut i = 0usize;
        loop {
            match self.peek_ahead(i) {
                Token::LBrack => depth += 1,
                Token::RBrack => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return false;
                    }
                }
                Token::Colon if depth == 1 => return true,
                Token::Eof => return false,
                _ => {}
            }
            i += 1;
        }
    }

    /// True jika token saat ini adalah `[` yang berisi colon `:` pada
    /// kedalaman 1 (di luar kurung / bracket bersarang) — menandakan unpacked
    /// RANGE `[msb:lsb]` (mis. `[Width-1:0]`, `[Last:0]`, `[3:0]`), bukan
    /// size-expr `[N]`/`[Width]`, dynamic `[$]`, atau associative `[int]`.
    /// Scan token maju tanpa konsumsi (teknik sama dengan `peek_is_packed_dim`).
    ///
    /// Dipakai untuk memutuskan range-vs-size saat bound memakai ident
    /// (parameter / enum member) sehingga colon-nya tidak terlihat di posisi
    /// 1/2 — mis. `p1::lc_tx_t [PmEnLastPos-1:0] pinmux_hw_debug_en;` di rv_dm.
    pub(crate) fn peek_bracket_has_range_colon(&self) -> bool {
        if self.peek() != &Token::LBrack {
            return false;
        }
        let mut depth = 0usize;
        let mut i = 0usize;
        loop {
            match self.peek_ahead(i) {
                Token::LBrack | Token::LParen | Token::LBrace => depth += 1,
                Token::RBrack | Token::RParen | Token::RBrace => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 && i > 0 {
                        return false;
                    }
                }
                Token::Colon if depth == 1 => return true,
                Token::Eof => return false,
                _ => {}
            }
            i += 1;
        }
    }

    /// Deteksi pola tipe user-defined dgn packed range diikuti nama port:
    /// `foo_t [7:0] name` (peek saat ini = `foo_t`, peek_ahead(1) = `[`).
    /// Bracket berisi colon (range `[7:0]`) dan SETELAH `]` ada ident
    /// (nama port). Ini membedakan dari unpacked dim (`mat_a [8]` — tidak
    /// ada colon, setelah `]` adalah koma/`)`) sehingga ident pertama tidak
    /// salah dimakan sebagai nama port oleh inner loop.
    pub(crate) fn peek_packed_range_followed_by_ident(&self) -> bool {
        let mut depth = 0usize;
        let mut i = 1usize;
        let mut saw_colon = false;
        loop {
            match self.peek_ahead(i) {
                Token::LBrack | Token::LParen | Token::LBrace => depth += 1,
                Token::RBrack | Token::RParen | Token::RBrace => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return saw_colon && matches!(self.peek_ahead(i + 1), Token::Ident(_));
                    }
                }
                Token::Colon if depth == 1 => saw_colon = true,
                Token::Eof => return false,
                _ => {}
            }
            i += 1;
        }
    }
}

