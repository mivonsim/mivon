//! Bus transaction recording — `doc/emulator/10-observability.md` (Transaction Analyzer).
//! Setiap read/write memori/MMIO lewat `MemoryMap` dapat direkam sebagai
//! `BusTransaction` dan diekspor ke JSON untuk analisis bus.

use serde::{Deserialize, Serialize};

/// Jenis transaksi bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransactionKind {
    /// Baca memori / MMIO.
    Read,
    /// Tulis memori / MMIO.
    Write,
}

/// Satu transaksi bus.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BusTransaction {
    /// Urutan transaksi (mulai dari 1).
    pub seq: u64,
    /// Read atau Write.
    pub kind: TransactionKind,
    /// Alamat guest fisik.
    pub addr: u64,
    /// Ukuran dalam byte (1, 2, 4, atau 8).
    pub size: u8,
    /// Nilai yang dibaca atau ditulis (little-endian).
    pub value: u64,
}

/// Kumpulan transaksi bus yang dapat diekspor ke JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransactionLog {
    pub transactions: Vec<BusTransaction>,
}

impl TransactionLog {
    pub fn new() -> Self {
        Self {
            transactions: Vec::new(),
        }
    }

    pub fn record(&mut self, kind: TransactionKind, addr: u64, size: u8, value: u64) {
        self.transactions.push(BusTransaction {
            seq: self.transactions.len() as u64 + 1,
            kind,
            addr,
            size,
            value,
        });
    }

    pub fn len(&self) -> usize {
        self.transactions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.transactions.is_empty()
    }

    /// Ekspor ke JSON pretty-print.
    pub fn export_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| format!("JSON: {}", e))
    }

    /// Ekspor ke JSON lines (satu transaksi per baris).
    pub fn export_jsonl(&self) -> Result<String, String> {
        let mut out = String::new();
        for t in &self.transactions {
            out.push_str(&serde_json::to_string(t).map_err(|e| format!("JSON: {}", e))?);
            out.push('\n');
        }
        Ok(out)
    }
}

impl Default for TransactionLog {
    fn default() -> Self {
        Self::new()
    }
}
