use super::*;

impl Parser {
    pub(crate) fn parse_module_item(&mut self) -> Result<Option<ModuleItem>, SimError> {
        // Drain antrean multi-assign dulu (lihat pending_assigns).
        if !self.pending_assigns.borrow().is_empty() {
            let item = self.pending_assigns.borrow_mut().remove(0);
            return Ok(Some(item));
        }
        self.push_depth()?;
        // Guard: if the token is `=`, skip to semi/end to avoid infinite loop
        if matches!(
            self.peek(),
            Token::BlockingAssign | Token::NonBlockingAssign
        ) {
            let _ = self.skip_until_semi_or_end();
            self.pop_depth();
            return Ok(None);
        }
        // Atribut (* ... *) sebelum module item — di-parse (bukan sekadar
        // dilewat) supaya anotasi Mivon (`mivon_region`/`mivon_irq`,
        // EMULATOR.md §10) menempel ke instance berikutnya. Item non-instance
        // tetap mengabaikan atribut persis seperti perilaku lama.
        if self.peek() == &Token::LParen && self.peek_ahead(1) == &Token::Star {
            let attrs = self.parse_attribute_entries();
            let mut result = self.parse_module_item();
            self.pop_depth();
            if let Ok(Some(ModuleItem::Instance(inst))) = result.as_mut() {
                inst.attrs.extend(attrs);
            }
            return result;
        }
        let result = self.parse_module_item_body();
        self.pop_depth();
        result
    }

    /// Skip seluruh construct assertion SVA di level module:
    /// `name: assert property (…) else begin … end` (hasil macro ASSERT
    /// prim_assert) maupun `assert (expr);`/`cover property …`. Tracking depth
    /// begin/end agar `else begin … end` dilewati utuh; berhenti di `end`
    /// (penutup else-begin) atau `;` di depth 0.
    pub(crate) fn skip_assert_item(&mut self) {
        let mut depth = 0i32; // begin/end
        let mut paren = 0i32; // ( ) — ident di dalam property TIDAK = batas item
        let mut saw_begin = false;
        loop {
            match self.peek() {
                Token::Eof => break,
                Token::Begin => {
                    saw_begin = true;
                    depth += 1;
                    self.advance();
                }
                Token::End => {
                    self.advance();
                    if saw_begin {
                        depth -= 1;
                        if depth <= 0 {
                            break;
                        }
                    } else {
                        break;
                    }
                }
                Token::LParen => {
                    paren += 1;
                    self.advance();
                }
                Token::RParen => {
                    paren = paren.saturating_sub(1);
                    self.advance();
                }
                Token::Semi => {
                    self.advance();
                    if depth <= 0 && paren <= 0 {
                        break;
                    }
                }
                // Assertion `... else `ASSERT_ERROR(X)` tanpa ';' sebelum
                // endinterface/endmodule/dll (OpenTitan prim_assert style) —
                // jangan menelan keyword penutup blok.
                Token::EndInterface
                | Token::Endmodule
                | Token::EndFunction
                | Token::EndTask
                | Token::EndGroup
                | Token::EndPackage
                | Token::EndGenerate => {
                    break;
                }
                // SVA tanpa aksi-else yang valid: preprocessor SKIP baris
                // macro tak dikenal → `else `\`ASSERT_ERROR(X)` jadi `else`
                // menggantung TANPA aksi (kmac_app_if.sv:178/185). Skip lanjut
                // menelan item berikut sampai `;` (header task!) → parser
                // resume di `fork :` = "skipping isolation_fork". Hentikan:
                // ident di depth 0 = label item baru; keyword item baru =
                // batas item berikut (tiada yang legal di dalam ekspresi
                // property tanpa parens/block).
                Token::Ident(_) if depth <= 0 && paren <= 0 => break,
                Token::Task
                | Token::Function
                | Token::Initial
                | Token::Final
                | Token::Always
                | Token::AlwaysComb
                | Token::AlwaysFF
                | Token::AlwaysLatch
                | Token::Assign
                | Token::Generate
                | Token::GenVar
                | Token::LocalParam
                | Token::Param
                | Token::Parameter
                    if paren <= 0 =>
                {
                    break
                }
                _ => {
                    self.advance();
                }
            }
        }
    }

}
