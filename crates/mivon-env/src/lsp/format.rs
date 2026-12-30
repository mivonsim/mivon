use super::*;

impl LspBackend {
    /// LSP-20: Format SystemVerilog source text.
    /// Uses lexer-based token grouping and indent/dedent logic.
    fn format_source(src: &str, indent_width: usize) -> String {
        use mivon_parser::lexer::Token;

        // 1. Tokenize.
        let mut lexer = Lexer::new(src);
        let mut tokens: Vec<(Token, usize, usize)> = Vec::new();
        loop {
            let (tok, line, col) = lexer.next_token();
            if matches!(tok, Token::Eof) {
                break;
            }
            if matches!(tok, Token::Error(_)) {
                continue;
            }
            tokens.push((tok, line, col));
        }

        // 2. Group tokens by source line.
        let mut lines: Vec<Vec<(Token, usize)>> = Vec::new();
        let mut cur: Vec<(Token, usize)> = Vec::new();
        let mut cur_line = 0usize;
        for (tok, line, col) in tokens {
            if cur_line == 0 {
                cur_line = line;
            }
            if line != cur_line {
                if !cur.is_empty() {
                    lines.push(std::mem::take(&mut cur));
                }
                cur_line = line;
            }
            cur.push((tok, col));
        }
        if !cur.is_empty() {
            lines.push(cur);
        }

        // 3. Render with dynamic indentation.
        let mut out = String::new();
        let mut base: usize = 0;
        for line_tokens in &lines {
            if line_tokens.is_empty() {
                continue;
            }
            let first = &line_tokens[0].0;
            let last = &line_tokens[line_tokens.len() - 1].0;

            // Dedent for closing keywords.
            if Self::is_dedent_token(first) {
                base = base.saturating_sub(1);
            }

            let text = Self::render_line_tokens(line_tokens);
            if text.trim().is_empty() {
                continue;
            }
            let indent = base;
            out.push_str(&" ".repeat(indent * indent_width));
            out.push_str(&text);
            out.push('\n');

            // Indent for block-opening keywords.
            if Self::is_indent_token(first) || Self::is_begin_token(last) {
                base += 1;
            }
        }
        out
    }

    fn is_indent_token(tok: &mivon_parser::lexer::Token) -> bool {
        use mivon_parser::lexer::Token;
        matches!(
            tok,
            Token::Module
                | Token::Interface
                | Token::Package
                | Token::Class
                | Token::Function
                | Token::Task
                | Token::Program
        )
    }

    fn is_dedent_token(tok: &mivon_parser::lexer::Token) -> bool {
        use mivon_parser::lexer::Token;
        matches!(
            tok,
            Token::Endmodule
                | Token::EndInterface
                | Token::EndPackage
                | Token::EndClass
                | Token::EndFunction
                | Token::EndTask
                | Token::EndProgram
                | Token::Endcase
                | Token::End
        )
    }

    fn is_begin_token(tok: &mivon_parser::lexer::Token) -> bool {
        use mivon_parser::lexer::Token;
        matches!(tok, Token::Begin)
    }

    /// Render a line of tokens into text.
    fn render_line_tokens(tokens: &[(mivon_parser::lexer::Token, usize)]) -> String {
        use mivon_parser::lexer::Token;
        let mut parts: Vec<String> = Vec::new();
        for (tok, _col) in tokens {
            let s: String = match tok {
                Token::Module => "module".into(),
                Token::Endmodule => "endmodule".into(),
                Token::Interface => "interface".into(),
                Token::EndInterface => "endinterface".into(),
                Token::Package => "package".into(),
                Token::EndPackage => "endpackage".into(),
                Token::Class => "class".into(),
                Token::EndClass => "endclass".into(),
                Token::Function => "function".into(),
                Token::EndFunction => "endfunction".into(),
                Token::Task => "task".into(),
                Token::EndTask => "endtask".into(),
                Token::Program => "program".into(),
                Token::Begin => "begin".into(),
                Token::End => "end".into(),
                Token::Endcase => "endcase".into(),
                Token::If => "if".into(),
                Token::Else => "else".into(),
                Token::Case => "case".into(),
                Token::CaseX => "casex".into(),
                Token::CaseZ => "casez".into(),
                Token::Default => "default".into(),
                Token::AlwaysComb => "always_comb".into(),
                Token::AlwaysFF => "always_ff".into(),
                Token::AlwaysLatch => "always_latch".into(),
                Token::Always => "always".into(),
                Token::Initial => "initial".into(),
                Token::Assign => "assign".into(),
                Token::Logic => "logic".into(),
                Token::Reg => "reg".into(),
                Token::Wire => "wire".into(),
                Token::Input => "input".into(),
                Token::Output => "output".into(),
                Token::Inout => "inout".into(),
                Token::Parameter => "parameter".into(),
                Token::LocalParam => "localparam".into(),
                Token::Signed => "signed".into(),
                Token::Unsigned => "unsigned".into(),
                Token::For => "for".into(),
                Token::While => "while".into(),
                Token::Repeat => "repeat".into(),
                Token::Foreach => "foreach".into(),
                Token::Return => "return".into(),
                Token::Generate => "generate".into(),
                Token::EndGenerate => "endgenerate".into(),
                Token::GenVar => "genvar".into(),
                Token::PosEdge => "posedge".into(),
                Token::NegEdge => "negedge".into(),
                Token::Import => "import".into(),
                Token::Export => "export".into(),
                Token::Ident(s) => {
                    parts.push(s.to_string());
                    continue;
                }
                Token::Number { value, .. } => {
                    parts.push(value.to_string());
                    continue;
                }
                Token::RealNum(s) => {
                    parts.push(s.to_string());
                    continue;
                }
                Token::StringLit(s) => {
                    // Re-escape: nilai tersimpan hasil decode lexer — render
                    // apa adanya membuat literal newline di tengah baris LSP
                    // (kelas bug sama dgn fmt roundtrip, fuzzer O3).
                    parts.push(Lexer::escape_string_literal(s.as_str()));
                    continue;
                }
                Token::Semi => ";".into(),
                Token::Colon => ":".into(),
                Token::Comma => ",".into(),
                Token::Dot => ".".into(),
                Token::LParen => "(".into(),
                Token::RParen => ")".into(),
                Token::LBrack => "[".into(),
                Token::RBrack => "]".into(),
                Token::LBrace => "{".into(),
                Token::RBrace => "}".into(),
                Token::Eq => "==".into(),
                Token::Equiv => "===".into(),
                Token::Neq => "!=".into(),
                Token::Lt => "<".into(),
                Token::NonBlockingAssign => "<=".into(),
                Token::Le => "<=".into(),
                Token::Gt => ">".into(),
                Token::Ge => ">=".into(),
                Token::Plus => "+".into(),
                Token::Minus => "-".into(),
                Token::Star => "*".into(),
                Token::Slash => "/".into(),
                Token::Percent => "%".into(),
                Token::Amp => "&".into(),
                Token::Pipe => "|".into(),
                Token::Caret => "^".into(),
                Token::Tilde => "~".into(),
                Token::Not => "!".into(),
                Token::Hash => "#".into(),
                Token::HashHash => "##".into(),
                Token::Arrow => "->".into(),
                Token::At => "@".into(),
                Token::Scope => "::".into(),
                Token::EndPrimitive => "endprimitive".into(),
                Token::Primitive => "primitive".into(),
                Token::EndProgram => "endprogram".into(),
                Token::BlockingAssign => "=".into(),
                Token::Null => "null".into(),
                _ => continue,
            };
            parts.push(s);
        }
        parts.join(" ")
    }

    /// LSP-10: Generate code actions from a diagnostic.
}
