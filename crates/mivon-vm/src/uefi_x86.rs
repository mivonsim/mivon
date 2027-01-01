//! UEFI (Unified Extensible Firmware Interface) untuk x86-64.
//!
//! Model minimal untuk boot loader/kernel awal:
//! - EFI System Table + Boot Services tabel (function pointer)
//! - Entry point dipanggil lewat far call (CS:RIP), bukan ECALL
//! - Memory services: AllocatePages, FreePages, GetMemoryMap
//! - LoadImage (PE32+ untuk x86-64)
//! - ExitBootServices (transfer kontrol ke kernel entry point)
//! - Register di `X86Cpu` via field `uefi_x86`
//!
//! Terpisah dari `uefi.rs` (RISC-V64, ECALL-based) karena konvenssi
//! pemanggilan berbeda (function pointer vs ECALL).

use crate::mem::{AccessFault, MemoryPort};

// EFI status codes.
pub const EFI_SUCCESS: u64 = 0;
pub const EFI_LOAD_ERROR: u64 = 1;
pub const EFI_INVALID_PARAMETER: u64 = 2;
pub const EFI_UNSUPPORTED: u64 = 3;
pub const EFI_BUFFER_TOO_SMALL: u64 = 5;
pub const EFI_NOT_FOUND: u64 = 6;
pub const EFI_OUT_OF_RESOURCES: u64 = 7;

// EFI Memory types.
pub const EFI_CONVENTIONAL_MEMORY: u64 = 7;
pub const EFI_LOADER_CODE: u64 = 4;
pub const EFI_LOADER_DATA: u64 = 5;
pub const EFI_BOOT_SERVICES_CODE: u64 = 6;
pub const EFI_BOOT_SERVICES_DATA: u64 = 7;
pub const EFI_RUNTIME_SERVICES_CODE: u64 = 8;
pub const EFI_RUNTIME_SERVICES_DATA: u64 = 9;

// EFI AllocateType.
pub const EFI_ALLOCATE_ANY_PAGES: u64 = 0;
pub const EFI_ALLOCATE_MAX_ADDRESS: u64 = 1;
pub const EFI_ALLOCATE_ADDRESS: u64 = 2;

// UEFI Boot Services function IDs (offset dalam Boot Services table).
pub const UEFI_BS_RAISE_TPL: usize = 0;
pub const UEFI_BS_RESTORE_TPL: usize = 1;
pub const UEFI_BS_ALLOCATE_PAGES: usize = 2;
pub const UEFI_BS_FREE_PAGES: usize = 3;
pub const UEFI_BS_GET_MEMORY_MAP: usize = 4;
pub const UEFI_BS_ALLOCATE_POOL: usize = 5;
pub const UEFI_BS_FREE_POOL: usize = 6;
pub const UEFI_BS_CREATE_EVENT: usize = 7;
pub const UEFI_BS_SET_TIMER: usize = 8;
pub const UEFI_BS_WAIT_FOR_EVENT: usize = 9;
pub const UEFI_BS_SIGNAL_EVENT: usize = 10;
pub const UEFI_BS_EXIT_BOOT_SERVICES: usize = 11;

// EFI System Table signature: "EFI SYST".
pub const EFI_SYSTEM_TABLE_SIGNATURE: u64 = 0x5453595320494245;
// EFI Boot Services signature: "LTBSERVICES" (little-endian).
pub const EFI_BOOT_SERVICES_SIGNATURE: u64 = 0x56524553544f424c;

// EFI Table Header (24 bytes).
#[repr(C)]
#[derive(Debug, Clone)]
pub struct EfiTableHeader {
    pub signature: u64,
    pub revision: u32,
    pub header_size: u32,
    pub crc32: u32,
    pub reserved: u32,
}

/// EFI Boot Services (minimal subset, function pointer per fungsi).
#[repr(C)]
#[derive(Debug, Clone)]
pub struct EfiBootServices {
    pub hdr: EfiTableHeader,
    pub raise_tpl: u64,          // offset 0x18
    pub restore_tpl: u64,        // offset 0x20
    pub allocate_pages: u64,     // offset 0x28
    pub free_pages: u64,         // offset 0x30
    pub get_memory_map: u64,     // offset 0x38
    pub allocate_pool: u64,      // offset 0x40
    pub free_pool: u64,          // offset 0x48
    pub create_event: u64,       // offset 0x50
    pub set_timer: u64,          // offset 0x58
    pub wait_for_event: u64,     // offset 0x60
    pub signal_event: u64,       // offset 0x68
    pub exit_boot_services: u64, // offset 0x70
}

/// EFI System Table.
#[repr(C)]
#[derive(Debug, Clone)]
pub struct EfiSystemTable {
    pub hdr: EfiTableHeader,
    pub firmware_vendor: u64,         // 0x28
    pub firmware_revision: u32,       // 0x30
    pub console_in_handle: u64,       // 0x38
    pub con_in: u64,                  // 0x40
    pub console_out_handle: u64,      // 0x48
    pub con_out: u64,                 // 0x50
    pub standard_error_handle: u64,   // 0x58
    pub std_err: u64,                 // 0x60
    pub runtime_services: u64,        // 0x68
    pub boot_services: u64,           // 0x70
    pub number_of_table_entries: u64, // 0x78
    pub configuration_table: u64,     // 0x80
}

/// Hasil install UEFI tables ke memori guest.
pub struct EfiTables {
    pub system_table_addr: u64,
    pub boot_services_addr: u64,
    pub runtime_services_addr: u64,
}

/// State UEFI x86-64 (satu instance per mesin).
#[derive(Debug, Clone)]
pub struct UefiX86 {
    pub enabled: bool,
    pub exit_boot_services_called: bool,
    pub kernel_entry_point: u64,
    /// Alokasi linear berikutnya untuk AllocatePages (sederhana).
    next_alloc_addr: u64,
}

impl UefiX86 {
    pub fn new() -> Self {
        Self {
            enabled: false,
            exit_boot_services_called: false,
            kernel_entry_point: 0,
            next_alloc_addr: 0x1000_0000, // mulai alokasi dari 256MB
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, val: bool) {
        self.enabled = val;
    }

    pub fn exit_boot_services_called(&self) -> bool {
        self.exit_boot_services_called
    }

    pub fn kernel_entry_point(&self) -> u64 {
        self.kernel_entry_point
    }

    pub fn set_kernel_entry_point(&mut self, addr: u64) {
        self.kernel_entry_point = addr;
    }

    /// AllocatePages: alokasi halaman dari RAM guest.
    pub fn allocate_pages(
        &mut self,
        mem: &mut dyn MemoryPort,
        _alloc_type: u64,
        size: u64,
        _mem_type: u64,
        addr_ptr: u64,
    ) -> Result<(), String> {
        let alloc_addr = self.next_alloc_addr;
        let pages = size.max(0x1000);
        self.next_alloc_addr += pages;

        // Tuliskan alamat alokasi ke pointer guest (little-endian 8 byte).
        let addr_le = alloc_addr.to_le_bytes();
        for (i, &b) in addr_le.iter().enumerate() {
            mem.write(addr_ptr + i as u64, 1, b as u64)
                .map_err(|e| format!("UEFI write 0x{:x}: {}", addr_ptr + i as u64, e))?;
        }

        Ok(())
    }

    /// FreePages: no-op stateful (tracked sederhana).
    pub fn free_pages(&mut self, _addr: u64, _pages: u64) -> Result<(), String> {
        Ok(())
    }

    /// GetMemoryMap: isi memory map sederhana (konvensional RAM).
    pub fn get_memory_map(
        &mut self,
        mem: &mut dyn MemoryPort,
        map_size_ptr: u64,
        map_ptr: u64,
        map_key_ptr: u64,
        desc_size_ptr: u64,
        desc_ver_ptr: u64,
    ) -> Result<(), String> {
        // Deskriptor memory map (32 byte per entri x86-64).
        let desc_size = 32u64;
        let num_entries = 1u64; // satu entri konvensional
        let total_size = desc_size * num_entries;
        let map_key = 1u64;
        let desc_version = 1u64;

        // Tuliskan map size.
        let val = total_size.to_le_bytes();
        for (i, &b) in val.iter().enumerate() {
            mem.write(map_size_ptr + i as u64, 1, b as u64)
                .map_err(|e| format!("UEFI write 0x{:x}: {}", map_size_ptr + i as u64, e))?;
        }
        // Tuliskan map key.
        let val = map_key.to_le_bytes();
        for (i, &b) in val.iter().enumerate() {
            mem.write(map_key_ptr + i as u64, 1, b as u64)
                .map_err(|e| format!("UEFI write 0x{:x}: {}", map_key_ptr + i as u64, e))?;
        }
        // Tuliskan descriptor size.
        let val = desc_size.to_le_bytes();
        for (i, &b) in val.iter().enumerate() {
            mem.write(desc_size_ptr + i as u64, 1, b as u64)
                .map_err(|e| format!("UEFI write 0x{:x}: {}", desc_size_ptr + i as u64, e))?;
        }
        // Tuliskan descriptor version.
        let val = desc_version.to_le_bytes();
        for (i, &b) in val.iter().enumerate() {
            mem.write(desc_ver_ptr + i as u64, 1, b as u64)
                .map_err(|e| format!("UEFI write 0x{:x}: {}", desc_ver_ptr + i as u64, e))?;
        }

        // Isi satu deskriptor memory map (RAM konvensional 4GB di 0).
        let desc = [
            7u64,        // Type: EfiConventionalMemory
            0u64,        // Padding
            0u64,        // PhysicalStart (low)
            0u64,        // PhysicalStart (high)
            0u64,        // VirtualStart (low)
            0u64,        // VirtualStart (high)
            0x100000u64, // NumberOfPages (1MB = 256 pages ~ sederhana)
            0x1000u64,   // Attribute
        ];
        for (i, &b) in desc.iter().enumerate() {
            mem.write(map_ptr + i as u64, 1, b)
                .map_err(|e| format!("UEFI write 0x{:x}: {}", map_ptr + i as u64, e))?;
        }

        Ok(())
    }

    /// ExitBootServices: tandai selesai, siap transfer kontrol ke kernel.
    pub fn exit_boot_services(&mut self, _image_handle: u64, _map_size: u64) -> Result<(), String> {
        self.exit_boot_services_called = true;
        Ok(())
    }

    /// LoadImage: muat PE32+ image ke memori guest, simpan entry point.
    pub fn load_image(
        &mut self,
        mem: &mut dyn MemoryPort,
        buffer_addr: u64,
        buffer_size: u64,
        image_handle_ptr: u64,
    ) -> Result<(), String> {
        // Baca PE magic ("PE\0\0" di offset 0).
        let pe_magic = read_mem_u32(mem, buffer_addr)?;
        if pe_magic != 0x0000_4550 {
            return Err("UEFI LoadImage: not a PE image".into());
        }

        // PE32+ Optional Header magic di offset 0x18 (FileHeader 20 byte + OptionalHeader magic 2 byte).
        let opt_magic = read_mem_u16(mem, buffer_addr + 24 + 0)?; // 20 (COFF header) + 0 (magic)
        if opt_magic != 0x020b {
            // PE32+ magic.
            return Err("UEFI LoadImage: not PE32+".into());
        }

        // Entry point di Optional Header offset 0x10 (AddressOfEntryPoint).
        let entry_offset = buffer_addr + 24 + 0x10;
        let entry_point = read_mem_u32(mem, entry_offset)? as u64;
        self.kernel_entry_point = entry_point;

        // Jumlah section di COFF header offset 6.
        let num_sections = read_mem_u16(mem, buffer_addr + 6)? as usize;
        let opt_header_size = read_mem_u16(mem, buffer_addr + 20)? as usize;
        let section_table_addr = buffer_addr + 24 + opt_header_size as u64;

        for i in 0..num_sections {
            let sec_offset = section_table_addr + i as u64 * 40;
            let sec_vaddr = read_mem_u32(mem, sec_offset + 12)? as u64;
            let sec_rsize = read_mem_u32(mem, sec_offset + 16)? as u64;
            let sec_raddr = read_mem_u32(mem, sec_offset + 20)? as u64;

            if sec_vaddr != 0 && sec_rsize > 0 {
                // Baca data section dari buffer per 4 byte.
                for offset in (0..sec_rsize).step_by(4) {
                    let src_addr = buffer_addr + sec_raddr + offset;
                    let read_size = if sec_rsize - offset >= 4 {
                        4
                    } else {
                        sec_rsize - offset
                    };
                    let data = read_mem_u32(mem, src_addr)?;
                    // Tulis ke memori guest di VirtualAddress.
                    for (j, &b) in data.to_le_bytes().iter().enumerate() {
                        let target = sec_vaddr + offset + j as u64;
                        if target < sec_vaddr + sec_rsize {
                            mem.write(target, 1, b as u64)
                                .map_err(|e| format!("UEFI write 0x{:x}: {}", target, e))?;
                        }
                    }
                }
            }
        }

        // Image handle = base address buffer.
        let image_handle = buffer_addr;
        let handle_le = image_handle.to_le_bytes();
        for (i, &b) in handle_le.iter().enumerate() {
            mem.write(image_handle_ptr + i as u64, 1, b as u64)
                .map_err(|e| format!("UEFI write 0x{:x}: {}", image_handle_ptr + i as u64, e))?;
        }

        Ok(())
    }
}

fn read_mem_u16(mem: &mut dyn MemoryPort, addr: u64) -> Result<u16, String> {
    let val = mem
        .read(addr, 2)
        .map_err(|e| format!("UEFI read 0x{:x}: {}", addr, e))?;
    Ok(u16::from_le_bytes([val as u8, (val >> 8) as u8]))
}

fn read_mem_u32(mem: &mut dyn MemoryPort, addr: u64) -> Result<u32, String> {
    let val = mem
        .read(addr, 4)
        .map_err(|e| format!("UEFI read 0x{:x}: {}", addr, e))?;
    Ok(u32::from_le_bytes([
        val as u8,
        (val >> 8) as u8,
        (val >> 16) as u8,
        (val >> 24) as u8,
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::{AccessFault, MemoryPort};

    struct FakeMem {
        data: Vec<u8>,
    }

    impl FakeMem {
        fn new(size: usize) -> Self {
            Self {
                data: vec![0; size],
            }
        }
        fn write(&mut self, addr: u64, bytes: &[u8]) {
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

    #[test]
    fn uefi_x86_new() {
        let uefi = UefiX86::new();
        assert!(!uefi.is_enabled());
        assert!(!uefi.exit_boot_services_called());
        assert_eq!(uefi.kernel_entry_point(), 0);
    }

    #[test]
    fn uefi_x86_enable() {
        let mut uefi = UefiX86::new();
        uefi.set_enabled(true);
        assert!(uefi.is_enabled());
    }

    #[test]
    fn uefi_x86_allocate_pages() {
        let mut uefi = UefiX86::new();
        let mut mem = FakeMem::new(0x2000_0000);
        let addr_ptr = 0x1000u64;

        uefi.allocate_pages(
            &mut mem,
            EFI_ALLOCATE_ANY_PAGES,
            0x1000,
            EFI_LOADER_DATA,
            addr_ptr,
        )
        .unwrap();

        // Baca kembali alamat alokasi.
        let mut buf = [0u8; 8];
        mem.read_exact(addr_ptr, &mut buf).unwrap();
        let alloc_addr = u64::from_le_bytes(buf);
        assert_eq!(alloc_addr, 0x1000_0000);
    }

    #[test]
    fn uefi_x86_exit_boot_services() {
        let mut uefi = UefiX86::new();
        uefi.exit_boot_services(0, 0).unwrap();
        assert!(uefi.exit_boot_services_called());
    }

    #[test]
    fn uefi_x86_load_image_invalid_pe() {
        let mut uefi = UefiX86::new();
        let mut mem = FakeMem::new(0x10000);
        // Tulis data bukan PE.
        mem.write(0x1000, &[0xDE, 0xAD, 0xBE, 0xEF]);

        let result = uefi.load_image(&mut mem, 0x1000, 4, 0x2000);
        assert!(result.is_err());
    }

    #[test]
    fn uefi_x86_load_image_pe32_plus() {
        let mut uefi = UefiX86::new();
        let mut mem = FakeMem::new(0x20000);
        let base = 0x1000u64;

        // PE header: PE signature di offset 0.
        mem.write(base, &[b'P', b'E', 0, 0]); // PE\0\0
                                              // COFF Header (20 byte) dimulai di offset 4.
                                              // offset 4+2 = 6: NumberOfSections.
        mem.write(base + 6, &[1u8, 0]); // 1 section
                                        // offset 4+16 = 20: SizeOfOptionalHeader.
        mem.write(base + 20, &[0x70, 0, 0, 0]); // 0x70 byte
                                                // Optional Header dimulai di offset 4+20 = 24.
                                                // offset 24+0: Magic PE32+ = 0x020b.
        mem.write(base + 24, &[0x0b, 0x02]);
        // offset 24+16 = 40 (0x28): AddressOfEntryPoint.
        mem.write(base + 0x28, &[0x10, 0x00, 0x00, 0x00]); // entry = 0x10
                                                           // Section table di offset 24 + 0x70 = 0x88.
                                                           // Section 0: VirtualAddress di 0x88+12 = 0x94.
        mem.write(base + 0x94, &[0x20, 0x00, 0x00, 0x00]); // VA = 0x20
                                                           // SizeOfRawData di 0x88+16 = 0x98.
        mem.write(base + 0x98, &[0x04, 0x00, 0x00, 0x00]); // 4 byte
                                                           // PointerToRawData di 0x88+20 = 0x9c.
        mem.write(base + 0x9c, &[0x30, 0x00, 0x00, 0x00]); // data di offset 0x30
                                                           // Data section di offset 0x30.
        mem.write(base + 0x30, &[0xDE, 0xAD, 0xBE, 0xEF]);

        let result = uefi.load_image(&mut mem, base, 0x200, 0x2000);
        assert!(result.is_ok());
        assert_eq!(uefi.kernel_entry_point(), 0x10);

        // Baca data yang dimuat di VA 0x20.
        let mut buf = [0u8; 4];
        mem.read_exact(0x20, &mut buf).unwrap();
        assert_eq!(buf, [0xDE, 0xAD, 0xBE, 0xEF]);
    }

    #[test]
    fn uefi_x86_get_memory_map() {
        let mut uefi = UefiX86::new();
        let mut mem = FakeMem::new(0x10000);
        let map_size_ptr = 0x1000u64;
        let map_ptr = 0x2000u64;
        let map_key_ptr = 0x3000u64;
        let desc_size_ptr = 0x4000u64;
        let desc_ver_ptr = 0x5000u64;

        uefi.get_memory_map(
            &mut mem,
            map_size_ptr,
            map_ptr,
            map_key_ptr,
            desc_size_ptr,
            desc_ver_ptr,
        )
        .unwrap();

        // Verifikasi map size = 32.
        let mut buf = [0u8; 8];
        mem.read_exact(map_size_ptr, &mut buf).unwrap();
        assert_eq!(u64::from_le_bytes(buf), 32);

        // Verifikasi map key = 1.
        mem.read_exact(map_key_ptr, &mut buf).unwrap();
        assert_eq!(u64::from_le_bytes(buf), 1);

        // Verifikasi desc size = 32.
        mem.read_exact(desc_size_ptr, &mut buf).unwrap();
        assert_eq!(u64::from_le_bytes(buf), 32);

        // Verifikasi desc version = 1.
        mem.read_exact(desc_ver_ptr, &mut buf).unwrap();
        assert_eq!(u64::from_le_bytes(buf), 1);

        // Verifikasi deskriptor: Type = 7 (ConventionalMemory).
        mem.read_exact(map_ptr, &mut buf[0..1]).unwrap();
        assert_eq!(buf[0], 7);
    }
}
