use super::*;

impl Parser {
    pub(crate) fn parse_syscall(&mut self) -> Result<Stmt, SimError> {
        // F20: posisi token `$` — dipakai diagnostic file:line:col.
        let sc_line = self.peek_line();
        let sc_col = self.peek_col();
        self.advance();
        let name_tok = self.peek().clone();
        let name = match &name_tok {
            Token::Ident(s) => {
                self.advance();
                *s
            }
            // Keyword tokens yang valid sebagai system call name ($assign, $deassign)
            Token::Assign => {
                self.advance();
                Symbol::intern("assign")
            }
            Token::Deassign => {
                self.advance();
                Symbol::intern("deassign")
            }
            // IEEE 1800-2017 §20.7: `$time`/`$realtime` adalah system FUNCTION
            // sah, dan `time`/`realtime` adalah keyword SV — jadi lexer
            // memverbatakannya sebagai Token::Time/Token::RealTime, BUKAN
            // Token::Ident. Tanpa lengan ini `$time;` ditolak "expected
            // system call name after $" karena nama system call tak pernah
            // bisa berupa keyword. Padanan di lengan `expr` sudah benar;
            // yang hilang hanya jalur statement.
            //
            // CATATAN: bentuk "fungsi sebagai statement" — value-nya dibuang
            // (IEEE tidak menyatakannya eksplisit, tapi `iverilog -g2012`
            // menerimanya) — konsisten denganuka mivon yang permisif
            // untuk VPI task. Lengan runtime sudah mengabaikan nilainya
            // tanpa panic.
            Token::Time => {
                self.advance();
                Symbol::intern("time")
            }
            Token::RealTime => {
                self.advance();
                Symbol::intern("realtime")
            }
            _ => {
                return Err(self
                    .err_with_code(DiagCode::ExpectedToken, "expected system call name after $"))
            }
        };
        match name.as_str() {
            "finish" | "stop" => {
                if self.peek() == &Token::LParen {
                    self.advance();
                    if self.peek() != &Token::RParen {
                        self.parse_expr(0)?;
                    }
                    self.expect(Token::RParen)?;
                }
                self.skip_semi();
                Ok(Stmt::SysFinish)
            }
            "time" | "printtimescale" | "showscopes" | "get_randcount" | "get_randstate" => {
                // $time / $printtimescale / $showscopes / $get_randcount / $get_randstate
                // dipanggil tanpa kurung (atau dengan kurung kosong).
                if self.peek() == &Token::LParen {
                    self.advance();
                    let mut args = Vec::new();
                    if self.peek() != &Token::RParen {
                        loop {
                            args.push(self.parse_expr(0)?);
                            if self.peek() == &Token::Comma {
                                self.advance();
                            } else {
                                break;
                            }
                        }
                    }
                    self.expect(Token::RParen)?;
                    Ok(Stmt::SysCall {
                        name,
                        args,
                        line: sc_line,
                        col: sc_col,
                    })
                } else {
                    // WAJIB `skip_semi`: jalur `$time;` yang baru diaktifkan
                    // (lihat lengan Token::Time di bawah) meninggalkan `;`
                    // di token stream. Tanpa ini, loop blok mem-parse `;`
                    // sebagai statement kedua yang spurious (`Stmt::Null`) —
                    // bentuk AST beda dari `$display;` (yang konsumsi `;`
                    // lewat `expect`) untuk konsep yang sama, dan menggeser
                    // hitungan statement yang dipakai `--timeline`/step
                    // debugging/line-coverage.
                    self.skip_semi();
                    Ok(Stmt::SysCall {
                        name,
                        args: vec![],
                        line: sc_line,
                        col: sc_col,
                    })
                }
            }
            _ => {
                // IEEE 1800-2017 §20.1 + §20 preamble (BNF `system_task_call`):
                // daftar argumen bersifat OPSIONAL, dan kurungnya sendiri boleh
                // DIHILANGKAN total — `$display;` (tanpa kurung) legal.
                // Lengan ini sebelumnya `expect(LParen)` tanpa syarat, jadi
                // SEMUA system task tanpa argumen ditolak:
                //   $display; $fflush; $monitor; $strobe; $fdisplay;
                //   $random; $urandom; $dumpvars; $exit; $stime;
                //   $ferror; $feof;
                // semuanya error E1002 "expected LParen, found Semi" padahal
                // sah (iverilog -g2012 menerima semuanya).
                //
                // Aturan: kalau token berikutnya BUKAN `(` → nol argumen.
                // Nol argumen tetap harus diikuti `;` supaya `$display "hi";`
                // (bukan SV sah — iverilog juga tolak) tetap ditolak dengan
                // pesan akurat, bukan diam-diam jadi `$display $display`.
                if self.peek() != &Token::LParen {
                    self.expect(Token::Semi)?;
                    return Ok(Stmt::SysCall {
                        name,
                        args: vec![],
                        line: sc_line,
                        col: sc_col,
                    });
                }
                self.expect(Token::LParen)?;
                let mut args = Vec::new();
                if self.peek() != &Token::RParen {
                    loop {
                        args.push(self.parse_expr(0)?);
                        if self.peek() == &Token::Comma
                            || matches!(
                                self.peek(),
                                Token::Input | Token::Output | Token::Inout | Token::Dot
                            )
                        {
                            if self.peek() == &Token::Comma {
                                self.advance();
                            }
                        } else {
                            break;
                        }
                    }
                }
                self.expect(Token::RParen)?;
                self.skip_semi();
                Ok(Stmt::SysCall {
                    name,
                    args,
                    line: sc_line,
                    col: sc_col,
                })
            }
        }
    }
}
