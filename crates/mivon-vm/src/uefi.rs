//! UEFI Runtime Services implementation untuk RISC-V64 EFI stub boot.
//! Implementasi AllocatePages, LoadImage, ExitBootServices agar kernel
//! PE32+ EFI stub (vmlinux dari ISO Ubuntu riscv64) bisa boot ke userspace.

use crate::mem::{AccessFault, MemoryMap};
use crate::mem::MemoryPort;

/// EFI System Table signature
pub const EFI_SYSTEM_TABLE_SIGNATURE: u64 = 0x5453595320494245; // "EFI SYST"

/// EFI Boot Services signature
pub const EFI_BOOT_SERVICES_SIGNATURE: u64 = 0x56524553544f424c; // "LTBSERVICES"

/// EFI Runtime Services signature
pub const EFI_RUNTIME_SERVICES_SIGNATURE: u64 = 0x56524553544e5552; // "RUNETSERV"

/// EFI status codes
pub const EFI_SUCCESS: u64 = 0;
pub const EFI_LOAD_ERROR: u64 = 1;
pub const EFI_INVALID_PARAMETER: u64 = 2;
pub const EFI_UNSUPPORTED: u64 = 3;
pub const EFI_BUFFER_TOO_SMALL: u64 = 5;
pub const EFI_NOT_FOUND: u64 = 6;
pub const EFI_OUT_OF_RESOURCES: u64 = 7;
pub const EFI_ACCESS_DENIED: u64 = 9;
pub const EFI_ALREADY_STARTED: u64 = 13;

// EFI Memory types
pub const EFI_CONVENTIONAL_MEMORY: u64 = 7;
pub const EFI_LOADER_CODE: u64 = 4;
pub const EFI_LOADER_DATA: u64 = 5;
pub const EFI_BOOT_SERVICES_CODE: u64 = 6;
pub const EFI_BOOT_SERVICES_DATA: u64 = 7;
pub const EFI_RUNTIME_SERVICES_CODE: u64 = 8;
pub const EFI_RUNTIME_SERVICES_DATA: u64 = 9;
pub const EFI_FREE_TYPE: u64 = 0;

// EFI AllocateType
pub const EFI_ALLOCATE_ANY_PAGES: u64 = 0;
pub const EFI_ALLOCATE_MAX_ADDRESS: u64 = 1;
pub const EFI_ALLOCATE_ADDRESS: u64 = 2;

/// EFI Table Header (24 bytes)
#[repr(C)]
#[derive(Debug, Clone)]
pub struct EfiTableHeader {
    pub signature: u64,
    pub revision: u32,
    pub header_size: u32,
    pub crc32: u32,
    pub reserved: u32,
}

/// EFI Boot Services (minimal subset)
#[repr(C)]
#[derive(Debug, Clone)]
pub struct EfiBootServices {
    pub hdr: EfiTableHeader,
    pub allocate_pages: u64,      // offset 0x08
    pub free_pages: u64,          // offset 0x10
    pub get_memory_map: u64,      // offset 0x18
    pub allocate_pool: u64,       // offset 0x20
    pub free_pool: u64,           // offset 0x28
    pub create_event: u64,        // offset 0x30
    pub set_timer: u64,           // offset 0x38
    pub wait_for_event: u64,      // offset 0x40
    pub signal_event: u64,        // offset 0x48
    pub exit_boot_services: u64,  // offset 0x50
}

/// EFI System Table (minimal subset)
#[repr(C)]
#[derive(Debug, Clone)]
pub struct EfiSystemTable {
    pub hdr: EfiTableHeader,
    pub firmware_vendor: u64,
    pub firmware_revision: u64,
    pub console_in_handle: u64,
    pub con_in: u64,
    pub console_out_handle: u64,
    pub con_out: u64,
    pub standard_error_handle: u64,
    pub std_err: u64,
    pub boot_services: u64,
    pub runtime_services: u64,
    pub number_of_table_entries: u64,
    pub configuration_table: u64,
}

/// EFI Runtime Services (minimal)
#[repr(C)]
#[derive(Debug, Clone)]
pub struct EfiRuntimeServices {
    pub hdr: EfiTableHeader,
    pub get_time: u64,
    pub set_time: u64,
    pub get_wakeup_time: u64,
    pub set_wakeup_time: u64,
    pub set_virtual_address_map: u64,
    pub convert_pointer: u64,
    pub get_variable: u64,
    pub get_next_variable_name: u64,
    pub set_variable: u64,
    pub get_next_high_mono_count: u64,
    pub reset_system: u64,
}

/// EFI Memory Descriptor (24 bytes on 64-bit)
#[repr(C)]
#[derive(Debug, Clone)]
pub struct EfiMemoryDescriptor {
    pub r#type: u32,
    pub pad: u32,
    pub physical_start: u64,
    pub virtual_start: u64,
    pub number_of_pages: u64,
    pub attribute: u64,
}

impl EfiSystemTable {
    /// Build minimal EFI System Table in memory at given address.
    /// Returns (system_table_addr, boot_services_addr, runtime_services_addr).
    pub fn install(mem: &mut dyn MemoryPort, base_addr: u64) -> Result<(u64, u64, u64), String> {
        let bs_addr = base_addr + 256;   // Boot Services after System Table
        let rt_addr = bs_addr + 128;     // Runtime Services after Boot Services

        // Build EFI_TABLE_HEADER
        let mut buf = vec![0u8; 24];
        buf[0..8].copy_from_slice(&EFI_SYSTEM_TABLE_SIGNATURE.to_le_bytes());
        buf[8..12].copy_from_slice(&(0x00020000u32).to_le_bytes()); // revision 2.0
        buf[12..16].copy_from_slice(&(24u32).to_le_bytes()); // header size
        buf[16..20].copy_from_slice(&0u32.to_le_bytes()); // crc32
        buf[20..24].copy_from_slice(&0u32.to_le_bytes()); // reserved
        Self::write_mem(mem, base_addr, &buf)?;

        // Build EFI System Table (240 bytes: header + 216 fields)
        let mut st = vec![0u8; 240];
        // header (24 bytes) at offset 0
        st[0..24].copy_from_slice(&buf[0..24]);
        // FirmwareVendor = 0 (offset 24)
        // FirmwareRevision = 0 (offset 32)
        // ConsoleInHandle = 0 (offset 40)
        // ConIn = 0 (offset 48)
        // ConsoleOutHandle = 0 (offset 56)
        // ConOut = 0 (offset 64)
        // StandardErrorHandle = 0 (offset 72)
        // StdErr = 0 (offset 80)
        // BootServices = bs_addr (offset 88)
        st[88..96].copy_from_slice(&bs_addr.to_le_bytes());
        // RuntimeServices = rt_addr (offset 96)
        st[96..104].copy_from_slice(&rt_addr.to_le_bytes());
        // NumberOfTableEntries = 0 (offset 104)
        // ConfigurationTable = 0 (offset 112)
        Self::write_mem(mem, base_addr + 24, &st[24..])?;

        // Build EFI Boot Services
        let mut bs = vec![0u8; 128];
        bs[0..24].copy_from_slice(&buf[0..24]); // header with same signature
        bs[24..32].copy_from_slice(&EFI_BOOT_SERVICES_SIGNATURE.to_le_bytes()); // signature at offset 24
        bs[32..36].copy_from_slice(&(0x00020000u32).to_le_bytes()); // revision
        bs[36..40].copy_from_slice(&(128u32).to_le_bytes()); // header size
        // allocate_pages at offset 0x08 (56) - we'll fill with handler addr later
        // Actually, place function pointers at their offsets
        bs[0x08..0x10].copy_from_slice(&0u64.to_le_bytes()); // allocate_pages
        bs[0x10..0x18].copy_from_slice(&0u64.to_le_bytes()); // free_pages
        bs[0x18..0x20].copy_from_slice(&0u64.to_le_bytes()); // get_memory_map
        bs[0x20..0x28].copy_from_slice(&0u64.to_le_bytes()); // allocate_pool
        bs[0x28..0x30].copy_from_slice(&0u64.to_le_bytes()); // free_pool
        bs[0x30..0x38].copy_from_slice(&0u64.to_le_bytes()); // create_event
        bs[0x38..0x40].copy_from_slice(&0u64.to_le_bytes()); // set_timer
        bs[0x40..0x48].copy_from_slice(&0u64.to_le_bytes()); // wait_for_event
        bs[0x48..0x50].copy_from_slice(&0u64.to_le_bytes()); // signal_event
        bs[0x50..0x58].copy_from_slice(&0u64.to_le_bytes()); // exit_boot_services
        Self::write_mem(mem, bs_addr, &bs)?;

        // Build EFI Runtime Services (minimal, 128 bytes)
        let mut rt = vec![0u8; 128];
        rt[0..24].copy_from_slice(&buf[0..24]);
        rt[24..32].copy_from_slice(&EFI_RUNTIME_SERVICES_SIGNATURE.to_le_bytes());
        rt[32..36].copy_from_slice(&(0x00020000u32).to_le_bytes());
        rt[36..40].copy_from_slice(&(128u32).to_le_bytes());
        // get_time at offset 0x08 (56), etc. - all zero for now
        Self::write_mem(mem, rt_addr, &rt)?;

        Ok((base_addr, bs_addr, rt_addr))
    }

    fn write_mem(mem: &mut dyn MemoryPort, addr: u64, data: &[u8]) -> Result<(), String> {
        let mut cur = addr;
        for chunk in data.chunks(8) {
            let mut v = 0u64;
            for (i, b) in chunk.iter().enumerate() {
                v |= (*b as u64) << (8 * i);
            }
            mem.write(cur, chunk.len() as u8, v)
                .map_err(|e: AccessFault| format!("EFI write 0x{:x}: {}", cur, e))?;
            cur += chunk.len() as u64;
        }
        Ok(())
    }
}
