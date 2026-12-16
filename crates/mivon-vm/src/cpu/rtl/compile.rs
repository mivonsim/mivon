//! Compile file RTL CPU (bisa lebih dari satu — wrapper + picorv32.v) → IrDesign.
//! Resolve id sinyal port bus dari module top.

use super::{CpuPorts, RtlLinkedCpu};
use mivon_elaboration::Elaborator;
use mivon_ir::IrDesign;
use mivon_parser::lexer::Lexer;
use mivon_parser::preprocessor::Preprocessor;

/// Compile file RTL CPU (bisa lebih dari satu — wrapper + picorv32.v) → IrDesign.
pub fn compile_cpu_rtl(files: &[String], top: &str) -> Result<IrDesign, String> {
    if files.is_empty() {
        return Err("--rtl-cpu: tidak ada file RTL CPU".into());
    }
    let mut combined = String::new();
    for path in files {
        let mut pp = Preprocessor::new();
        let processed = pp
            .preprocess_file(path)
            .map_err(|e| format!("{}: {}", path, e))?;
        combined.push_str(&format!("`line 1 \"{}\"\n", path));
        combined.push_str(&processed);
        combined.push('\n');
    }
    let mut pp = Preprocessor::new();
    let preprocessed = pp
        .preprocess(&combined, None)
        .map_err(|e| format!("preprocessor: {}", e))?;
    let mut lexer = Lexer::new(&preprocessed);
    let mut tokens = Vec::new();
    loop {
        let (tok, line, col) = lexer.next_token();
        if tok == mivon_parser::lexer::Token::Eof {
            break;
        }
        tokens.push((tok, line, col));
    }
    let file_line_map = lexer.file_line_map.clone();
    let first_source = if file_line_map.is_empty() {
        "<rtl-cpu>".to_string()
    } else {
        file_line_map[0].2.clone()
    };
    let mut parser = mivon_parser::Parser::new(tokens, &first_source)
        .with_source_lines(&preprocessed)
        .with_file_line_map(file_line_map);
    let design = parser.parse_design().map_err(|e| e.to_string())?;
    let source_lines: Vec<String> = preprocessed.lines().map(|s| s.to_string()).collect();
    let mut elaborator = Elaborator::with_source(design, source_lines, first_source);
    let ir = elaborator
        .elaborate(
            Some(top),
            mivon_elaboration::ElaborateMode::StrictSimulation,
        )
        .map_err(|e| e.to_string())?;
    Ok(ir)
}

/// Resolve id sinyal port bus dari module top.
pub fn resolve_ports(design: &IrDesign) -> Result<CpuPorts, String> {
    let find = |name: &str| {
        design
            .top
            .signals
            .iter()
            .position(|s| s.name.as_str() == name)
    };
    macro_rules! need {
        ($($f:ident = $n:literal),* $(,)?) => {
            $(
                let $f = find($n).ok_or_else(|| {
                    format!(
                        "port '{}' tidak ditemukan di module top '{}' — CPU RTL harus punya antarmuka bus (clk, resetn, mem_valid, mem_instr, mem_addr, mem_wdata, mem_wstrb, mem_ready, mem_rdata, trap)",
                        $n, design.top.name.as_str()
                    )
                })?;
            )*
        };
    }
    need!(
        clk = "clk",
        resetn = "resetn",
        mem_valid = "mem_valid",
        mem_instr = "mem_instr",
        mem_addr = "mem_addr",
        mem_wdata = "mem_wdata",
        mem_wstrb = "mem_wstrb",
        mem_ready = "mem_ready",
        mem_rdata = "mem_rdata",
        trap = "trap",
    );
    Ok(CpuPorts {
        clk,
        resetn,
        mem_valid,
        mem_instr,
        mem_addr,
        mem_wdata,
        mem_wstrb,
        mem_ready,
        mem_rdata,
        trap,
        // Opsional: Direct RTL Device (MMIO decode + UART console di RTL).
        // Tidak ada di top → None (perilaku RAM-only, kompatibel ke belakang).
        mmio_sel: find("mmio_sel"),
        uart_tx_done: find("uart_tx_done"),
        uart_tx_byte: find("uart_tx_byte"),
        uart_rx_wr: find("uart_rx_wr"),
        uart_rx_din: find("uart_rx_din"),
        uart_rx_pending: find("uart_rx_pending"),
        reg_pc: find("u_cpu.reg_pc"),
    })
}
