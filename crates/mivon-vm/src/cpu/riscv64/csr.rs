//! CSR helper untuk Rv64Cpu.
//!
//! `trap`, `trap_s`, `mret`, `sret`, `pending_interrupt` didefinisikan di
//! `execute.rs`; `csr_read`/`csr_write` didefinisikan di `execute.rs`.
//! Modul ini disediakan untuk konstanta CSR dan potensi ekspansi S-mode.
