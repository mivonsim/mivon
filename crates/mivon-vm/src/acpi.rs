//! ACPI (Advanced Configuration and Power Interface) untuk x86-64.
//!
//! Temukan dan parse tabel ACPI dari memori guest:
//! - RSDP (Root System Description Pointer) — entri awal, dicari via signature
//!   "RSD PTR " di memori rendah / EBDA.
//! - RSDT / XSDT — daftar pointer ke tabel ACPI lainnya.
//! - FADT (Fixed ACPI Description Table) — info platform dasar.
//! - MADT (Multiple APIC Description Table) — daftar Local APIC + I/O APIC,
//!   digunakan untuk konfigurasi IO-APIC (base address, GPIO base, dsb.).
//!
//! Model minimal: semua tabel dibaca langsung dari memori guest lewat
//! `MemoryPort`. Tidak ada AML interpreter (dipecah ke fase selanjutnya).

use crate::mem::{AccessFault, MemoryPort};

/// Signature RSDP (8 byte): "RSD PTR ".
const RSDP_SIG: &[u8; 8] = b"RSD PTR ";
// Signatures tabel ACPI (4 byte).
const RSDT_SIG: &[u8; 4] = b"RSDT";
const XSDT_SIG: &[u8; 4] = b"XSDT";
const FADT_SIG: &[u8; 4] = b"FACP";
const MADT_SIG: &[u8; 4] = b"APIC";

// ACPI structure version.
const RSDP_REV_1: u8 = 0;
const RSDP_REV_2: u8 = 2;

// MADT entry types.
const MADT_TYPE_LOCAL_APIC: u8 = 0;
const MADT_TYPE_IO_APIC: u8 = 1;

// Hasil parse MADT: daftar entri I/O APIC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IoApicEntry {
    pub apic_id: u8,
    pub apic_base: u32, // MMIO base I/O APIC
    pub gsi_base: u32,  // Global System Interrupt base
}

/// Hasil parse tabel ACPI.
pub struct AcpiTables {
    /// Alamat RSDP yang ditemukan.
    pub rsdp_addr: Option<u32>,
    /// Alamat XSDT (rev 2+) atau RSDT (rev 1).
    pub xsdt_addr: Option<u32>,
    pub rsdt_addr: Option<u32>,
    /// Alamat FADT.
    pub fadt_addr: Option<u32>,
    /// Alamat MADT.
    pub madt_addr: Option<u32>,
    /// Entri I/O APIC dari MADT.
    pub io_apics: Vec<IoApicEntry>,
    /// Entri Local APIC dari MADT (acpi_processor_id, apic_id).
    pub local_apics: Vec<(u8, u8)>,
}

impl AcpiTables {
    pub fn new() -> Self {
        Self {
            rsdp_addr: None,
            xsdt_addr: None,
            rsdt_addr: None,
            fadt_addr: None,
            madt_addr: None,
            io_apics: Vec::new(),
            local_apics: Vec::new(),
        }
    }

    /// Cari RSDP di memori: scan daerah 0x000E0000–0x000FFFFF (BIOS area)
    /// dan EBDA via pointer di 0x40E.
    pub fn find_rsdp(mem: &mut dyn MemoryPort) -> Option<u32> {
        // Coba EBDA pointer di 0x40E.
        if let Ok(ebda_seg) = Self::read16(mem, 0x40E) {
            let ebda_base = (ebda_seg as u32) << 4;
            if let Some(addr) = Self::scan_for_rsdp(mem, ebda_base, 1024) {
                return Some(addr);
            }
        }
        // Scan BIOS area 0xE0000–0xFFFFF, step 16 byte.
        Self::scan_for_rsdp(mem, 0x000E_0000, 0x0010_0000 - 0x000E_0000)
    }

    fn read16(mem: &mut dyn MemoryPort, addr: u64) -> Result<u16, AccessFault> {
        let mut buf = [0u8; 2];
        mem.read_exact(addr, &mut buf)?;
        Ok(u16::from_le_bytes(buf))
    }

    fn read32(mem: &mut dyn MemoryPort, addr: u64) -> Result<u32, AccessFault> {
        let mut buf = [0u8; 4];
        mem.read_exact(addr, &mut buf)?;
        Ok(u32::from_le_bytes(buf))
    }

    fn read64(mem: &mut dyn MemoryPort, addr: u64) -> Result<u64, AccessFault> {
        let mut buf = [0u8; 8];
        mem.read_exact(addr, &mut buf)?;
        Ok(u64::from_le_bytes(buf))
    }

    fn scan_for_rsdp(mem: &mut dyn MemoryPort, base: u32, len: u32) -> Option<u32> {
        let mut off = 0;
        while off + RSDP_SIG.len() as u32 <= len {
            let addr = base as u64 + off as u64;
            let mut buf = [0u8; 8];
            if mem.read_exact(addr, &mut buf).is_ok() && buf == *RSDP_SIG {
                // Validasi checksum RSDP (rev 1: 20 byte, rev 2+: 36 byte).
                let mut full = [0u8; 36];
                if mem.read_exact(addr, &mut full[0..20]).is_ok() {
                    let rev = full[15];
                    let total = if rev >= RSDP_REV_2 { 36 } else { 20 };
                    if mem.read_exact(addr, &mut full[0..total]).is_ok()
                        && Self::checksum8(&full[0..total]) == 0
                    {
                        return Some(addr as u32);
                    }
                }
            }
            off += 16;
        }
        None
    }

    fn checksum8(bytes: &[u8]) -> u8 {
        let mut s: u8 = 0;
        for &b in bytes {
            s = s.wrapping_add(b);
        }
        s
    }

    /// Parse semua tabel ACPI dari memori, dimulai dari RSDP.
    pub fn parse(mem: &mut dyn MemoryPort) -> Self {
        let mut tables = Self::new();
        let Some(rsdp_addr) = Self::find_rsdp(mem) else {
            return tables;
        };
        tables.rsdp_addr = Some(rsdp_addr);

        // Baca RSDP (rev 1: 20 byte, rev 2+: 36 byte).
        let mut rsdp = [0u8; 36];
        if mem.read_exact(rsdp_addr as u64, &mut rsdp[0..20]).is_err() {
            return tables;
        }
        let rev = rsdp[15];

        if rev >= RSDP_REV_2 {
            if mem.read_exact(rsdp_addr as u64, &mut rsdp).is_ok() {
                match Self::read64(mem, rsdp_addr as u64 + 24) {
                    Ok(xsdt) => {
                        tables.xsdt_addr = Some(xsdt as u32);
                        tables.parse_xsdt_or_rsdt(mem, xsdt as u32, true);
                    }
                    Err(_) => {}
                }
            }
        } else {
            match Self::read32(mem, rsdp_addr as u64 + 16) {
                Ok(rsdt) => {
                    tables.rsdt_addr = Some(rsdt);
                    tables.parse_xsdt_or_rsdt(mem, rsdt, false);
                }
                Err(_) => {}
            }
        }

        tables
    }

    fn parse_xsdt_or_rsdt(&mut self, mem: &mut dyn MemoryPort, addr: u32, is_xsdt: bool) {
        let entry_size: usize = if is_xsdt { 8 } else { 4 };
        let len = match Self::read32(mem, addr as u64 + 4) {
            Ok(l) => l as usize,
            Err(_) => return,
        };
        if len < 36 || len > 0x10000 {
            return;
        }
        let mut tbl = vec![0u8; len];
        if mem.read_exact(addr as u64, &mut tbl).is_err() {
            return;
        }
        if Self::checksum8(&tbl) != 0 {
            return;
        }
        let count = (len - 36) / entry_size;
        let mut off = 36;
        for _ in 0..count {
            if off + entry_size > tbl.len() {
                break;
            }
            let tbl_addr = if is_xsdt {
                match Self::read64(mem, addr as u64 + off as u64) {
                    Ok(a) => a as u32,
                    Err(_) => break,
                }
            } else {
                match Self::read32(mem, addr as u64 + off as u64) {
                    Ok(a) => a,
                    Err(_) => break,
                }
            };
            off += entry_size;
            self.discover_table(mem, tbl_addr);
        }
    }

    fn discover_table(&mut self, mem: &mut dyn MemoryPort, addr: u32) {
        let sig = match Self::read_sig(mem, addr) {
            Some(s) => s,
            None => return,
        };
        let len = match Self::read32(mem, addr as u64 + 4) {
            Ok(l) => l as usize,
            Err(_) => return,
        };
        if len < 8 || len > 0x10000 {
            return;
        }

        if sig == *FADT_SIG {
            self.fadt_addr = Some(addr);
        } else if sig == *MADT_SIG {
            self.madt_addr = Some(addr);
            self.parse_madt(mem, addr, len);
        }
    }

    fn parse_madt(&mut self, mem: &mut dyn MemoryPort, addr: u32, len: usize) {
        let mut tbl = vec![0u8; len];
        if mem.read_exact(addr as u64, &mut tbl).is_err() {
            return;
        }
        if Self::checksum8(&tbl) != 0 {
            return;
        }
        // MADT header: local APIC address di offset 4.
        let mut off = 44; // offset setelah header MADT
        while off + 2 <= tbl.len() {
            let entry_type = tbl[off];
            let entry_len = tbl[off + 1] as usize;
            if entry_len < 2 || off + entry_len > tbl.len() {
                break;
            }
            match entry_type {
                MADT_TYPE_LOCAL_APIC if entry_len >= 8 => {
                    let processor_id = tbl[off + 2];
                    let apic_id = tbl[off + 3];
                    self.local_apics.push((processor_id, apic_id));
                }
                MADT_TYPE_IO_APIC if entry_len >= 14 => {
                    let apic_id = tbl[off + 2];
                    let apic_base = u32::from_le_bytes([
                        tbl[off + 6],
                        tbl[off + 7],
                        tbl[off + 8],
                        tbl[off + 9],
                    ]);
                    let gsi_base = u32::from_le_bytes([
                        tbl[off + 10],
                        tbl[off + 11],
                        tbl[off + 12],
                        tbl[off + 13],
                    ]);
                    self.io_apics.push(IoApicEntry {
                        apic_id,
                        apic_base,
                        gsi_base,
                    });
                }
                _ => {}
            }
            off += entry_len;
        }
    }

    fn read_sig(mem: &mut dyn MemoryPort, addr: u32) -> Option<[u8; 4]> {
        let mut buf = [0u8; 4];
        mem.read_exact(addr as u64, &mut buf).ok().map(|_| buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::{AccessFault, MemoryPort};

    /// Memori tirisan yang menyimpan tabel ACPI sintetis.
    struct FakeMem {
        data: Vec<u8>,
    }

    impl FakeMem {
        fn new(size: usize) -> Self {
            Self {
                data: vec![0; size],
            }
        }
        fn write(&mut self, addr: u32, bytes: &[u8]) {
            let a = addr as usize;
            self.data[a..a + bytes.len()].copy_from_slice(bytes);
        }
    }

    impl MemoryPort for FakeMem {
        fn read(&self, addr: u64, size: u8) -> Result<u64, AccessFault> {
            let a = addr as usize;
            if a + size as usize > self.data.len() {
                return Err(AccessFault {
                    addr,
                    reason: "out of bounds".into(),
                });
            }
            let mut val: u64 = 0;
            for i in 0..size as usize {
                val |= (self.data[a + i] as u64) << (i * 8);
            }
            Ok(val)
        }
        fn write(&mut self, addr: u64, size: u8, val: u64) -> Result<(), AccessFault> {
            let a = addr as usize;
            if a + size as usize > self.data.len() {
                return Err(AccessFault {
                    addr,
                    reason: "out of bounds".into(),
                });
            }
            for i in 0..size as usize {
                self.data[a + i] = (val >> (i * 8)) as u8;
            }
            Ok(())
        }
        fn region_of(&self, _addr: u64) -> Option<crate::mem::RegionRef> {
            None
        }
    }

    /// Bangun RSDP dengan checksum valid.
    fn build_rsdp(rev: u8, table_ptr: u32) -> Vec<u8> {
        let total = if rev >= 2 { 36 } else { 20 };
        let mut rsdp = vec![0u8; total];
        rsdp[0..8].copy_from_slice(RSDP_SIG);
        rsdp[15] = rev;
        if rev >= 2 {
            rsdp[24..32].copy_from_slice(&(table_ptr as u64).to_le_bytes());
        } else {
            rsdp[16..20].copy_from_slice(&table_ptr.to_le_bytes());
        }
        // Checksum di offset 8 (covers seluruh struktur RSDP).
        let sum: u8 = rsdp.iter().cloned().fold(0u8, |a, b| a.wrapping_add(b));
        rsdp[8] = sum.wrapping_neg();
        // Extended checksum di offset 28 untuk rev 2+ (covers 36 byte).
        if rev >= 2 {
            let sum2: u8 = rsdp.iter().cloned().fold(0u8, |a, b| a.wrapping_add(b));
            rsdp[28] = sum2.wrapping_neg();
        }
        rsdp
    }

    /// Bangun SDT (RSDT/XSDT) dengan checksum valid.
    fn build_sdt(sig: &[u8; 4], entry_ptrs: &[u64], is_xsdt: bool) -> Vec<u8> {
        let entry_size: usize = if is_xsdt { 8 } else { 4 };
        let len = 36 + entry_ptrs.len() * entry_size;
        let mut sdt = vec![0u8; len];
        sdt[0..4].copy_from_slice(sig);
        sdt[4..8].copy_from_slice(&(len as u32).to_le_bytes());
        let mut off = 36;
        for &ptr in entry_ptrs {
            if is_xsdt {
                sdt[off..off + 8].copy_from_slice(&ptr.to_le_bytes());
            } else {
                sdt[off..off + 4].copy_from_slice(&(ptr as u32).to_le_bytes());
            }
            off += entry_size;
        }
        let sum: u8 = sdt.iter().cloned().fold(0u8, |a, b| a.wrapping_add(b));
        // Checksum byte is at offset 8 of SDT header.
        sdt[8] = sum.wrapping_neg();
        sdt
    }

    /// Bangun MADT dengan checksum valid, entri Local APIC dan I/O APIC.
    fn build_madt(
        local_apic_addr: u32,
        lapics: &[(u8, u8)],
        io_apics: &[(u8, u32, u32)],
    ) -> Vec<u8> {
        let mut body = Vec::new();
        for &(proc_id, apic_id) in lapics {
            body.push(MADT_TYPE_LOCAL_APIC);
            body.push(8);
            body.push(proc_id);
            body.push(apic_id);
            body.push(0); // flags (processor enabled)
            body.extend_from_slice(&[0, 0, 0]); // reserved (3 bytes)
        }
        for &(apic_id, apic_base, gsi_base) in io_apics {
            body.push(MADT_TYPE_IO_APIC);
            body.push(14); // total entry length
            body.push(apic_id);
            body.extend_from_slice(&[0, 0, 0]); // reserved (3 bytes)
            body.extend_from_slice(&apic_base.to_le_bytes()); // address (4 bytes)
            body.extend_from_slice(&gsi_base.to_le_bytes()); // gsi base (4 bytes)
        }
        let body_len = body.len();
        let total_len = 44 + body_len;
        let mut madt = vec![0u8; total_len];
        madt[0..4].copy_from_slice(MADT_SIG);
        madt[4..8].copy_from_slice(&(total_len as u32).to_le_bytes());
        madt[8] = 1; // revision
        madt[9] = 0; // checksum placeholder
        madt[10..16].copy_from_slice(&[0u8; 6]); // OEM ID
        madt[16..24].copy_from_slice(&[0u8; 8]); // OEM Table ID
        madt[24..28].copy_from_slice(&[0u8; 4]); // OEM Revision
        madt[28..32].copy_from_slice(&[0u8; 4]); // Creator ID
        madt[32..36].copy_from_slice(&[0u8; 4]); // Creator Revision
        madt[36..40].copy_from_slice(&local_apic_addr.to_le_bytes()); // Local APIC Address
        madt[40..44].copy_from_slice(&[0u8; 4]); // reserved
        madt[44..44 + body_len].copy_from_slice(&body);
        let sum: u8 = madt.iter().cloned().fold(0u8, |a, b| a.wrapping_add(b));
        madt[9] = sum.wrapping_neg(); // checksum at offset 9
        madt
    }

    #[test]
    fn acpi_checksum8() {
        let bytes = [0x01, 0x02, 0x03, 0xFA];
        assert_eq!(AcpiTables::checksum8(&bytes), 0);
    }

    #[test]
    fn acpi_find_rsdp_in_bios_area() {
        let mut mem = FakeMem::new(0x200000);
        let rsdp_addr = 0x000E_0010u32;
        let rsdp = build_rsdp(1, 0x000F_0000);
        mem.write(rsdp_addr, &rsdp);
        assert_eq!(AcpiTables::find_rsdp(&mut mem), Some(rsdp_addr));
    }

    #[test]
    fn acpi_parse_rsdp_rev1() {
        let mut mem = FakeMem::new(0x200000);
        let rsdp_addr = 0x000E_0010u32;
        let rsdt_addr = 0x000F_0000u32;
        mem.write(rsdp_addr, &build_rsdp(1, rsdt_addr));
        // RSDT at rsdt_addr with one FADT entry at 0x0010_0000.
        let rsdt = build_sdt(RSDT_SIG, &[0x0010_0000u64], false);
        mem.write(rsdt_addr, &rsdt);
        // FADT at 0x100000.
        let fadt = build_sdt(FADT_SIG, &[], false);
        mem.write(0x0010_0000, &fadt);

        let tables = AcpiTables::parse(&mut mem);
        assert_eq!(tables.rsdp_addr, Some(rsdp_addr));
        assert_eq!(tables.rsdt_addr, Some(rsdt_addr));
        assert_eq!(tables.fadt_addr, Some(0x0010_0000));
    }

    #[test]
    fn acpi_parse_rsdp_rev2_xsdt() {
        let mut mem = FakeMem::new(0x200000);
        let rsdp_addr = 0x000E_0010u32;
        let xsdt_addr = 0x000F_0000u32;
        mem.write(rsdp_addr, &build_rsdp(2, xsdt_addr));
        // XSDT at xsdt_addr with one MADT entry at 0x0010_0000.
        let xsdt = build_sdt(XSDT_SIG, &[0x0010_0000u64], true);
        mem.write(xsdt_addr, &xsdt);
        // MADT at 0x100000.
        let madt = build_madt(0xFEE00000, &[(0, 1)], &[(2, 0xFEC00000, 0)]);
        mem.write(0x0010_0000, &madt);

        let tables = AcpiTables::parse(&mut mem);
        assert_eq!(tables.xsdt_addr, Some(xsdt_addr));
        assert_eq!(tables.madt_addr, Some(0x0010_0000));
        assert_eq!(tables.local_apics, vec![(0, 1)]);
        assert_eq!(tables.io_apics.len(), 1);
        assert_eq!(tables.io_apics[0].apic_id, 2);
        assert_eq!(tables.io_apics[0].apic_base, 0xFEC00000);
    }

    #[test]
    fn acpi_no_rsdp_returns_empty() {
        let mut mem = FakeMem::new(0x200000);
        // No RSDP signature anywhere.
        let tables = AcpiTables::parse(&mut mem);
        assert_eq!(tables.rsdp_addr, None);
        assert!(tables.io_apics.is_empty());
    }
}
