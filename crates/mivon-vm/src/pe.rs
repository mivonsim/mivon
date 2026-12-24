//! Parser PE32+ (Portable Executable) untuk EFI stub RISC-V — EMULATOR.md §12.
//!
//! EFI stub kernel (vmlinux dari ISO Ubuntu riscv64) berbentuk PE32+.
//! Loader cukup untuk: baca section headers, dapatkan AddressOfEntryPoint,
//! muat section ke memori, kembalikan entry point VA.

use crate::mem::{AccessFault, MemoryPort};

pub const PE_MAGIC: [u8; 4] = [0x50, 0x45, 0x00, 0x00];
pub const PE_MACHINE_RISCV64: u16 = 0x5064;
pub const PE_OPT_MAGIC_PE32PLUS: u16 = 0x020b;

/// Section header PE (40 byte).
#[derive(Debug, Clone)]
pub struct PeSection {
    pub name: [u8; 8],
    pub virtual_size: u32,
    pub virtual_address: u32,
    pub size_of_raw_data: u32,
    pub pointer_to_raw_data: u32,
    pub characteristics: u32,
}

/// Header PE32+ (field yang dibutuhkan loader).
#[derive(Debug, Clone)]
pub struct PeHeader {
    pub machine: u16,
    pub number_of_sections: u16,
    pub size_of_optional_header: u16,
    pub address_of_entry_point: u64,
    pub image_base: u64,
    pub sections: Vec<PeSection>,
}

fn rd_u16_le(d: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([d[off], d[off + 1]])
}
fn rd_u32_le(d: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([d[off], d[off + 1], d[off + 2], d[off + 3]])
}
fn rd_u64_le(d: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        d[off],
        d[off + 1],
        d[off + 2],
        d[off + 3],
        d[off + 4],
        d[off + 5],
        d[off + 6],
        d[off + 7],
    ])
}

/// Parse PE32+ header + section table.
pub fn parse_pe(data: &[u8]) -> Result<PeHeader, String> {
    if data.len() < 96 {
        return Err("PE: data terlalu pendek".into());
    }

    // COFF header @ offset setelah "PE\0\0". Cari "PE\0\0" dari awal
    // (biasanya di offset 0x40 untuk EFI stub).
    let pe_off = find_pe_signature(data).ok_or("PE: signature tidak ditemukan")?;
    if pe_off + 4 > data.len() || &data[pe_off..pe_off + 4] != PE_MAGIC.as_slice() {
        return Err("PE: bukan file PE (magic salah)".into());
    }
    let coff_off = pe_off + 4;
    if coff_off + 20 > data.len() {
        return Err("PE: COFF header kepotong".into());
    }

    let machine = rd_u16_le(data, coff_off);
    let number_of_sections = rd_u16_le(data, coff_off + 2);
    let size_of_optional_header = rd_u16_le(data, coff_off + 16);

    let opt_off = coff_off + 20;
    if opt_off + size_of_optional_header as usize > data.len() {
        return Err("PE: optional header melebihi file".into());
    }
    let opt_magic = rd_u16_le(data, opt_off);
    if opt_magic != PE_OPT_MAGIC_PE32PLUS {
        return Err(format!(
            "PE: optional header magic 0x{:04x} bukan PE32+",
            opt_magic
        ));
    }

    // PE32+ Optional Header:
    //   AddressOfEntryPoint @ opt_off + 16 (u32)
    //   ImageBase           @ opt_off + 24 (u64)
    let address_of_entry_point = rd_u32_le(data, opt_off + 16) as u64;
    let image_base = rd_u64_le(data, opt_off + 24);

    // Section table setelah optional header.
    let sec_off = opt_off + size_of_optional_header as usize;
    let sec_size = 40;
    if sec_off + number_of_sections as usize * sec_size > data.len() {
        return Err("PE: section table melebihi file".into());
    }

    let mut sections = Vec::new();
    for i in 0..number_of_sections as usize {
        let so = sec_off + i * sec_size;
        let mut name = [0u8; 8];
        name.copy_from_slice(&data[so..so + 8]);
        sections.push(PeSection {
            name,
            virtual_size: rd_u32_le(data, so + 8),
            virtual_address: rd_u32_le(data, so + 12),
            size_of_raw_data: rd_u32_le(data, so + 16),
            pointer_to_raw_data: rd_u32_le(data, so + 20),
            characteristics: rd_u32_le(data, so + 36),
        });
    }

    Ok(PeHeader {
        machine,
        number_of_sections,
        size_of_optional_header,
        address_of_entry_point,
        image_base,
        sections,
    })
}

/// Cari offset signature "PE\0\0".
fn find_pe_signature(data: &[u8]) -> Option<usize> {
    data.windows(4).position(|w| w == PE_MAGIC.as_slice())
}

/// Load semua section PE ke `mem` (VA = section.VirtualAddress).
/// Kembalikan entry point VA.
pub fn load_pe(data: &[u8], mem: &mut dyn MemoryPort) -> Result<(u64, Vec<(u64, u64)>), String> {
    let header = parse_pe(data)?;
    if header.machine != PE_MACHINE_RISCV64 {
        return Err(format!("PE: mesin 0x{:x} bukan RISC-V64", header.machine));
    }

    let mut loaded: Vec<(u64, u64)> = Vec::new(); // (vaddr, size)
    for sec in &header.sections {
        if sec.size_of_raw_data == 0 {
            continue;
        }
        let raw_end = (sec.pointer_to_raw_data as u64 + sec.size_of_raw_data as u64) as usize;
        if raw_end > data.len() {
            return Err(format!(
                "PE section '{}' raw data melebihi file",
                core::str::from_utf8(&sec.name).unwrap_or("?")
            ));
        }
        let payload = &data[sec.pointer_to_raw_data as usize..raw_end];
        let mut buf = payload.to_vec();
        if sec.virtual_size > sec.size_of_raw_data {
            buf.resize(sec.virtual_size as usize, 0);
        }
        let mut vaddr = header.image_base.wrapping_add(sec.virtual_address as u64);
        // Tulis per potongan ≤ 8 byte via MemoryPort (byte granularity).
        for chunk in buf.chunks(8) {
            let mut v = 0u64;
            for (i, b) in chunk.iter().enumerate() {
                v |= (*b as u64) << (8 * i);
            }
            mem.write(vaddr, chunk.len() as u8, v)
                .map_err(|e: AccessFault| format!("PE write 0x{:x}: {}", vaddr, e))?;
            vaddr = vaddr.wrapping_add(chunk.len() as u64);
        }
        loaded.push((sec.virtual_address as u64, buf.len() as u64));
    }

    let entry = header
        .image_base
        .wrapping_add(header.address_of_entry_point);
    Ok((entry, loaded))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bangun PE32+ minimal RISC-V64: 1 section .text di VA 0x8000_0000.
    fn make_pe64(entry_rva: u64, section_vaddr: u64, payload: &[u8]) -> Vec<u8> {
        // DOS stub (64 byte) + "PE\0\0" @ 0x40
        let mut d = vec![0u8; 0x40 + 4 + 20 + 96 + 40]; // dos + pe + coff + opt + 1 section
                                                        // DOS stub
        d[0] = 0x4d;
        d[1] = 0x5a; // "MZ"
                     // PE signature @ 0x40
        d[0x40..0x44].copy_from_slice(&PE_MAGIC);
        // COFF header @ 0x44
        d[0x44..0x46].copy_from_slice(&PE_MACHINE_RISCV64.to_le_bytes()); // Machine
        d[0x46..0x48].copy_from_slice(&1u16.to_le_bytes()); // NumberOfSections
        d[0x54..0x56].copy_from_slice(&96u16.to_le_bytes()); // SizeOfOptionalHeader
                                                             // Optional header PE32+ @ 0x58
        d[0x58..0x5a].copy_from_slice(&PE_OPT_MAGIC_PE32PLUS.to_le_bytes()); // Magic
        d[0x68..0x6c].copy_from_slice(&(entry_rva as u32).to_le_bytes()); // AddressOfEntryPoint (u32)
        d[0x70..0x78].copy_from_slice(&0x8000_0000u64.to_le_bytes()); // ImageBase
                                                                      // Section table @ 0x58 + 96 = 0xb8
        let so = 0xb8;
        d[so..so + 8].copy_from_slice(b".text\0\0\0");
        d[so + 8..so + 12].copy_from_slice(&(payload.len() as u32).to_le_bytes()); // VirtualSize
        d[so + 12..so + 16].copy_from_slice(&(section_vaddr as u32).to_le_bytes()); // VirtualAddress
        d[so + 16..so + 20].copy_from_slice(&(payload.len() as u32).to_le_bytes()); // SizeOfRawData
        let ptr = d.len() as u32;
        d[so + 20..so + 24].copy_from_slice(&ptr.to_le_bytes()); // PointerToRawData (setelah header)
        d[so + 36..so + 40].copy_from_slice(&0x60000020u32.to_le_bytes()); // Characteristics (CODE|EXECUTE|READ)
                                                                           // Section data
        d.extend_from_slice(payload);
        d
    }

    #[test]
    fn test_parse_pe64() {
        let d = make_pe64(0x1000, 0x8000_0000, &[0x13, 0x00, 0x00, 0x00]);
        let h = parse_pe(&d).expect("parse");
        assert_eq!(h.machine, PE_MACHINE_RISCV64);
        assert_eq!(h.address_of_entry_point, 0x1000);
        assert_eq!(h.image_base, 0x8000_0000);
        assert_eq!(h.sections.len(), 1);
        assert_eq!(h.sections[0].virtual_address, 0x8000_0000);
    }

    #[test]
    fn test_load_pe_segment() {
        let payload = [0x13, 0x01, 0x00, 0x00];
        // ImageBase = 0x8000_0000, section RVA = 0 → VA = 0x8000_0000.
        let d = make_pe64(0x1000, 0, &payload);
        let mut m = crate::mem::MemoryMap::new();
        m.add(
            crate::mem::RamRegion::new(
                mivon_core::intern::Symbol::intern("ram"),
                0x8000_0000,
                0x1000,
                crate::mem::RegionKind::Ram,
                false,
            )
            .unwrap(),
        )
        .unwrap();
        let (entry, _loaded) = load_pe(&d, &mut m).expect("load");
        assert_eq!(entry, 0x8000_0000 + 0x1000);
        let payload = [0x13u8, 0x01, 0x00, 0x00];
        let mut got = [0u8; 4];
        for i in 0..4 {
            let v = m.read(0x8000_0000 + i as u64, 1).expect("read");
            got[i] = v as u8;
        }
        assert_eq!(&got, &payload);
    }
}
