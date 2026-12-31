//! TLB (Translation Lookaside Buffer) cache untuk terjemahan halaman x86-64.
//! Additif dan konservatif:
//! - Hanya diisi untuk operasi **baca** (write=false), sehingga atribut
//!   writable/read-only dari walk paging tidak perlu di-replikasi; tulis
//!   selalu melalui walk yang memeriksa hak akses.
//! - Hanya entri present yang di-cache; #PF tetap dihasilkan walk.
//! - Di-invalidasi pada penulisan CR3 (ganti ruang alamat) dan perubahan
//!   mode paging (CR0.PG, CR4.PAE, EFER.LME).
//! Miss selalu fallback ke walk paging yang benar, jadi TLB tidak pernah
//! menghasilkan translasi salah kecuali entri usang (dicegah invalidasi).

const TLB_ENTRIES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TlbEntry {
    valid: bool,
    vpn: u64, // virtual page number (linear address >> 12)
    ppn: u64, // physical page number (physical address >> 12)
}

pub(crate) struct Tlb {
    entries: [TlbEntry; TLB_ENTRIES],
    next: usize,
}

impl Tlb {
    pub(crate) fn new() -> Self {
        Self {
            entries: [TlbEntry {
                valid: false,
                vpn: 0,
                ppn: 0,
            }; TLB_ENTRIES],
            next: 0,
        }
    }

    pub(crate) fn invalidate_all(&mut self) {
        for e in &mut self.entries {
            e.valid = false;
        }
        self.next = 0;
    }

    /// Invalidate satu entri halaman (invlpg): hapus entri TLB yang cocok
    /// `vpn` bila ada. Tidak ada efek bila halaman tidak di-cache.
    pub(crate) fn invalidate_page(&mut self, vpn: u64) {
        for e in &mut self.entries {
            if e.valid && e.vpn == vpn {
                e.valid = false;
            }
        }
    }

    /// Cari terjemahan halaman untuk operasi baca. `Some(ppn)` bila hit dan
    /// present; `None` bila miss.
    pub(crate) fn lookup(&self, vpn: u64) -> Option<u64> {
        for e in &self.entries {
            if e.valid && e.vpn == vpn {
                return Some(e.ppn);
            }
        }
        None
    }

    /// Masukkan terjemahan (gantikan entri terlama, round-robin).
    pub(crate) fn insert(&mut self, vpn: u64, ppn: u64) {
        let idx = self.next % TLB_ENTRIES;
        self.next = self.next.wrapping_add(1);
        self.entries[idx] = TlbEntry {
            valid: true,
            vpn,
            ppn,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tlb_lookup_miss_then_hit() {
        let mut tlb = Tlb::new();
        assert_eq!(tlb.lookup(0x1000), None);
        tlb.insert(0x1000, 0x2000);
        assert_eq!(tlb.lookup(0x1000), Some(0x2000));
        // Beda VPN → miss.
        assert_eq!(tlb.lookup(0x1001), None);
    }

    #[test]
    fn tlb_invalidate_all_clears() {
        let mut tlb = Tlb::new();
        tlb.insert(0x1000, 0x2000);
        tlb.insert(0x2000, 0x3000);
        assert_eq!(tlb.lookup(0x1000), Some(0x2000));
        tlb.invalidate_all();
        assert_eq!(tlb.lookup(0x1000), None);
        assert_eq!(tlb.lookup(0x2000), None);
    }

    #[test]
    fn tlb_invalidate_page_removes_only_target() {
        let mut tlb = Tlb::new();
        tlb.insert(0x1000, 0x2000);
        tlb.insert(0x2000, 0x3000);
        tlb.insert(0x3000, 0x4000);
        // Hapus hanya VPN 0x2000.
        tlb.invalidate_page(0x2000);
        assert_eq!(tlb.lookup(0x1000), Some(0x2000), "VPN lain tetap ada");
        assert_eq!(tlb.lookup(0x2000), None, "target di-invalidasi");
        assert_eq!(tlb.lookup(0x3000), Some(0x4000), "VPN lain tetap ada");
        // Invalidate VPN yang tidak ada → tidak ada efek.
        tlb.invalidate_page(0x9999);
        assert_eq!(tlb.lookup(0x1000), Some(0x2000));
    }

    #[test]
    fn tlb_round_robin_overwrites_oldest() {
        let mut tlb = Tlb::new();
        for i in 0..TLB_ENTRIES + 4 {
            tlb.insert(i as u64, (i + 100) as u64);
        }
        // 4 entri paling tua (0..4) harus terhapus; entri baru masih ada.
        assert_eq!(tlb.lookup(0), None);
        assert_eq!(tlb.lookup(1), None);
        assert_eq!(
            tlb.lookup(TLB_ENTRIES as u64),
            Some((TLB_ENTRIES as u64) + 100)
        );
    }
}
