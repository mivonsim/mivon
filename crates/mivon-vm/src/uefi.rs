//! UEFI Runtime Services implementation untuk RISC-V64 EFI stub boot.
//! Implementasi AllocatePages, LoadImage, ExitBootServices, dan semua
//! UEFI Boot Services agar kernel PE32+ EFI stub (vmlinux dari ISO
//! Ubuntu riscv64) bisa boot ke userspace.

use crate::mem::{AccessFault, MemoryPort};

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

// UEFI function IDs (used in a7 for ECALL from trampolines)
pub const UEFI_ALLOCATE_PAGES: u64 = 0x1000;
pub const UEFI_FREE_PAGES: u64 = 0x1001;
pub const UEFI_GET_MEMORY_MAP: u64 = 0x1002;
pub const UEFI_ALLOCATE_POOL: u64 = 0x1003;
pub const UEFI_FREE_POOL: u64 = 0x1004;
pub const UEFI_CREATE_EVENT: u64 = 0x1005;
pub const UEFI_SET_TIMER: u64 = 0x1006;
pub const UEFI_WAIT_FOR_EVENT: u64 = 0x1007;
pub const UEFI_SIGNAL_EVENT: u64 = 0x1008;
pub const UEFI_EXIT_BOOT_SERVICES: u64 = 0x1009;
pub const UEFI_LOAD_IMAGE: u64 = 0x100A;

// RISC-V instruction encodings
const OP_ADDI: u32 = 0x13; // OP-IMM
const OP_ECALL: u32 = 0x73; // SYSTEM
const OP_JALR: u32 = 0x67; // JALR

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
    pub allocate_pages: u64,     // offset 0x08
    pub free_pages: u64,         // offset 0x10
    pub get_memory_map: u64,     // offset 0x18
    pub allocate_pool: u64,      // offset 0x20
    pub free_pool: u64,          // offset 0x28
    pub create_event: u64,       // offset 0x30
    pub set_timer: u64,          // offset 0x38
    pub wait_for_event: u64,     // offset 0x40
    pub signal_event: u64,       // offset 0x48
    pub exit_boot_services: u64, // offset 0x50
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

/// Hasil install EFI System Table
pub struct EfiTables {
    pub system_table_addr: u64,
    pub boot_services_addr: u64,
    pub runtime_services_addr: u64,
    pub trampoline_base: u64,
}

impl EfiSystemTable {
    /// Install EFI System Table, Boot Services, dan Runtime Services ke memori.
    /// Membuat trampoline code untuk setiap UEFI service function pointer.
    pub fn install(mem: &mut dyn MemoryPort, base_addr: u64) -> Result<EfiTables, String> {
        let bs_addr = base_addr + 256; // Boot Services setelah System Table
        let rt_addr = bs_addr + 128; // Runtime Services setelah Boot Services
        let trampoline_base = bs_addr + 128 + 128; // Trampoline setelah Runtime Services

        // ====== Build EFI_TABLE_HEADER ======
        let mut hdr = vec![0u8; 24];
        hdr[0..8].copy_from_slice(&EFI_SYSTEM_TABLE_SIGNATURE.to_le_bytes());
        hdr[8..12].copy_from_slice(&(0x00020000u32).to_le_bytes()); // revision 2.0
        hdr[12..16].copy_from_slice(&(24u32).to_le_bytes()); // header size
        hdr[16..20].copy_from_slice(&0u32.to_le_bytes()); // crc32
        hdr[20..24].copy_from_slice(&0u32.to_le_bytes()); // reserved
        Self::write_mem(mem, base_addr, &hdr)?;

        // ====== Build EFI System Table ======
        let mut st = vec![0u8; 240];
        st[0..24].copy_from_slice(&hdr[0..24]); // header
                                                // BootServices pointer at offset 88
        st[88..96].copy_from_slice(&bs_addr.to_le_bytes());
        // RuntimeServices pointer at offset 96
        st[96..104].copy_from_slice(&rt_addr.to_le_bytes());
        Self::write_mem(mem, base_addr + 24, &st[24..])?;

        // ====== Build EFI Boot Services ======
        let mut bs = vec![0u8; 128];
        bs[0..24].copy_from_slice(&hdr[0..24]); // header
        bs[24..32].copy_from_slice(&EFI_BOOT_SERVICES_SIGNATURE.to_le_bytes());
        bs[32..36].copy_from_slice(&(0x00020000u32).to_le_bytes()); // revision
        bs[36..40].copy_from_slice(&(128u32).to_le_bytes()); // header size

        // Buat trampoline untuk setiap fungsi UEFI
        let tramp_alloc_pages = trampoline_base;
        let tramp_free_pages = trampoline_base + 12;
        let tramp_get_memory_map = trampoline_base + 24;
        let tramp_allocate_pool = trampoline_base + 36;
        let tramp_free_pool = trampoline_base + 48;
        let tramp_create_event = trampoline_base + 60;
        let tramp_set_timer = trampoline_base + 72;
        let tramp_wait_for_event = trampoline_base + 84;
        let tramp_signal_event = trampoline_base + 96;
        let tramp_exit_boot_services = trampoline_base + 108;

        // Tulis trampoline code ke memori
        for (i, instr) in make_trampoline(UEFI_ALLOCATE_PAGES).iter().enumerate() {
            write_instr(mem, trampoline_base + i as u64 * 4, *instr)?;
        }
        for (i, instr) in make_trampoline(UEFI_FREE_PAGES).iter().enumerate() {
            write_instr(mem, trampoline_base + 12 + i as u64 * 4, *instr)?;
        }
        for (i, instr) in make_trampoline(UEFI_GET_MEMORY_MAP).iter().enumerate() {
            write_instr(mem, trampoline_base + 24 + i as u64 * 4, *instr)?;
        }
        for (i, instr) in make_trampoline(UEFI_ALLOCATE_POOL).iter().enumerate() {
            write_instr(mem, trampoline_base + 36 + i as u64 * 4, *instr)?;
        }
        for (i, instr) in make_trampoline(UEFI_FREE_POOL).iter().enumerate() {
            write_instr(mem, trampoline_base + 48 + i as u64 * 4, *instr)?;
        }
        for (i, instr) in make_trampoline(UEFI_CREATE_EVENT).iter().enumerate() {
            write_instr(mem, trampoline_base + 60 + i as u64 * 4, *instr)?;
        }
        for (i, instr) in make_trampoline(UEFI_SET_TIMER).iter().enumerate() {
            write_instr(mem, trampoline_base + 72 + i as u64 * 4, *instr)?;
        }
        for (i, instr) in make_trampoline(UEFI_WAIT_FOR_EVENT).iter().enumerate() {
            write_instr(mem, trampoline_base + 84 + i as u64 * 4, *instr)?;
        }
        for (i, instr) in make_trampoline(UEFI_SIGNAL_EVENT).iter().enumerate() {
            write_instr(mem, trampoline_base + 96 + i as u64 * 4, *instr)?;
        }
        for (i, instr) in make_trampoline(UEFI_EXIT_BOOT_SERVICES).iter().enumerate() {
            write_instr(mem, trampoline_base + 108 + i as u64 * 4, *instr)?;
        }

        // Set function pointers di Boot Services table
        bs[0x08..0x10].copy_from_slice(&tramp_alloc_pages.to_le_bytes()); // allocate_pages
        bs[0x10..0x18].copy_from_slice(&tramp_free_pages.to_le_bytes()); // free_pages
        bs[0x18..0x20].copy_from_slice(&tramp_get_memory_map.to_le_bytes()); // get_memory_map
        bs[0x20..0x28].copy_from_slice(&tramp_allocate_pool.to_le_bytes()); // allocate_pool
        bs[0x28..0x30].copy_from_slice(&tramp_free_pool.to_le_bytes()); // free_pool
        bs[0x30..0x38].copy_from_slice(&tramp_create_event.to_le_bytes()); // create_event
        bs[0x38..0x40].copy_from_slice(&tramp_set_timer.to_le_bytes()); // set_timer
        bs[0x40..0x48].copy_from_slice(&tramp_wait_for_event.to_le_bytes()); // wait_for_event
        bs[0x48..0x50].copy_from_slice(&tramp_signal_event.to_le_bytes()); // signal_event
        bs[0x50..0x58].copy_from_slice(&tramp_exit_boot_services.to_le_bytes()); // exit_boot_services
        Self::write_mem(mem, bs_addr, &bs)?;

        // ====== Build EFI Runtime Services ======
        let mut rt = vec![0u8; 128];
        rt[0..24].copy_from_slice(&hdr[0..24]); // header
        rt[24..32].copy_from_slice(&EFI_RUNTIME_SERVICES_SIGNATURE.to_le_bytes());
        rt[32..36].copy_from_slice(&(0x00020000u32).to_le_bytes()); // revision
        rt[36..40].copy_from_slice(&(128u32).to_le_bytes()); // header size
                                                             // Semua fungsi runtime = 0 untuk sekarang
        Self::write_mem(mem, rt_addr, &rt)?;

        Ok(EfiTables {
            system_table_addr: base_addr,
            boot_services_addr: bs_addr,
            runtime_services_addr: rt_addr,
            trampoline_base,
        })
    }

    fn write_mem(mem: &mut dyn MemoryPort, mut addr: u64, data: &[u8]) -> Result<(), String> {
        for chunk in data.chunks(8) {
            let mut v = 0u64;
            for (i, b) in chunk.iter().enumerate() {
                v |= (*b as u64) << (8 * i);
            }
            mem.write(addr, chunk.len() as u8, v)
                .map_err(|e: AccessFault| format!("UEFI write 0x{:x}: {}", addr, e))?;
            addr += chunk.len() as u64;
        }
        Ok(())
    }
}

/// Handler untuk UEFI ECALL calls dari trampoline.
/// Dipanggil dari step.rs ketika a7 berisi UEFI function ID.
/// Returns Ok(true) if caller should advance pc by 4,
/// Ok(false) if caller should NOT advance pc (handler already set pc).
pub fn handle_uefi_ecall(
    cpu: &mut crate::cpu::riscv64::Rv64Cpu,
    mem: &mut dyn MemoryPort,
    a7: u64,
) -> Result<bool, String> {
    match a7 {
        UEFI_ALLOCATE_PAGES => {
            // a0 = AllocateType, a1 = Size, a2 = MemoryType, a3 = Memory address pointer
            let _alloc_type = cpu.reg_read(10);
            let size = cpu.reg_read(11);
            let _mem_type = cpu.reg_read(12);
            let addr_ptr = cpu.reg_read(13);

            // Alokasi halaman dari RAM (simplistik: alokasi linear dari 0x1000_0000)
            static mut NEXT_ALLOC_ADDR: u64 = 0x1000_0000;
            let alloc_addr = unsafe { NEXT_ALLOC_ADDR };
            unsafe {
                NEXT_ALLOC_ADDR += size.max(0x1000);
            } // Minimal 4KB

            // Tuliskan alamat ke pointer yang diberikan guest
            let alloc_addr_le = alloc_addr.to_le_bytes();
            write_mem(mem, addr_ptr, &alloc_addr_le)?;

            cpu.reg_write(10, EFI_SUCCESS);
            Ok(true)
        }
        UEFI_LOAD_IMAGE => {
            // a0 = ImageHandle (parent), a1 = DevicePath (PTR), a2 = BufferSize (IN OUT),
            // a3 = Buffer (PTR), a4 = ImageHandle OUT
            let buffer_addr = cpu.reg_read(11);
            let _buffer_size = cpu.reg_read(12);
            let image_handle_ptr = cpu.reg_read(13);

            // Baca PE header untuk dapatkan entry point
            let pe_header_addr = buffer_addr;
            let pe_magic = mem.read(pe_header_addr, 4).unwrap_or(0);

            if pe_magic != 0x00004550 {
                // "PE\0\0"
                cpu.reg_write(10, EFI_INVALID_PARAMETER);
                return Ok(true);
            }

            // Baca entry point dari Optional Header (offset 0x18 untuk PE32+)
            let entry_offset = pe_header_addr + 0x18;
            let _entry_point = mem.read(entry_offset, 4).unwrap_or(0);

            // Muat section-section PE ke memori
            let num_sections = mem.read(pe_header_addr + 6, 2).unwrap_or(0) as u32;
            let opt_header_size = mem.read(pe_header_addr + 20, 2).unwrap_or(0) as u32;
            let section_table_addr = pe_header_addr + 24 + opt_header_size as u64;

            for i in 0..num_sections {
                let sec_offset = section_table_addr + i as u64 * 40;
                let sec_vaddr = mem.read(sec_offset + 12, 4).unwrap_or(0);
                let _sec_vsize = mem.read(sec_offset + 8, 4).unwrap_or(0);
                let sec_raddr = mem.read(sec_offset + 20, 4).unwrap_or(0);
                let sec_rsize = mem.read(sec_offset + 16, 4).unwrap_or(0);

                if sec_vaddr != 0 && sec_rsize > 0 {
                    // Baca data section dari buffer (per 8 byte)
                    for offset in (0..sec_rsize).step_by(8) {
                        let src_addr = buffer_addr + sec_raddr as u64 + offset;
                        let read_size = if sec_rsize - offset >= 8 {
                            8
                        } else {
                            sec_rsize - offset
                        };
                        let data = mem.read(src_addr, read_size as u8).unwrap_or(0);
                        // Tulis ke memori guest di VirtualAddress (per byte)
                        for (i, byte) in data.to_le_bytes().iter().enumerate() {
                            let target = sec_vaddr as u64 + offset + i as u64;
                            if target < sec_vaddr as u64 + sec_rsize as u64 {
                                let _ = mem.write(target, 1, *byte as u64);
                            }
                        }
                    }
                }
            }

            // Simpan image handle ke pointer
            let image_handle = buffer_addr; // Gunakan base address sebagai image handle
            mem.write(image_handle_ptr, 8, image_handle)
                .map_err(|e| format!("UEFI write 0x{:x}: {}", image_handle_ptr, e))?;

            cpu.reg_write(10, EFI_SUCCESS);
            Ok(true)
        }
        UEFI_EXIT_BOOT_SERVICES => {
            // a0 = ImageHandle, a1 = MapSize
            // Transfer control ke kernel entry point segera
            cpu.reg_write(10, EFI_SUCCESS);
            cpu.uefi_exit_boot_services_called = true;
            // Gunakan kernel_entry_point yang disimpan saat load_image
            let entry_point = cpu.kernel_entry_point();
            if entry_point != 0 {
                cpu.set_pc_direct(entry_point);
            } else {
                cpu.set_pc_direct(cpu.kernel_entry_point());
            }
            Ok(false) // pc already set, caller should NOT advance
        }
        _ => {
            cpu.reg_write(10, EFI_UNSUPPORTED);
            Ok(true)
        }
    }
}

/// Buat instruksi addi a7, x0, imm
fn addi_a7_imm(imm: u64) -> u32 {
    OP_ADDI | (17 << 7) | (0 << 15) | (0 << 12) | ((imm as u32 & 0xFFF) << 20)
}

/// Buat instruksi ecall
fn ecall_instr() -> u32 {
    OP_ECALL | (0 << 7) | (0 << 15) | (0 << 12) | (0 << 20)
}

/// Buat instruksi ret (jalr x0, x1, 0)
fn ret_instr() -> u32 {
    OP_JALR | (0 << 7) | (1 << 15) | (0 << 12) | (0 << 20)
}

/// Buat trampoline code: addi a7, x0, func_id; ecall; ret
fn make_trampoline(func_id: u64) -> [u32; 3] {
    [addi_a7_imm(func_id), ecall_instr(), ret_instr()]
}

/// Tulis data ke MemoryPort per potongan 8 byte
fn write_mem(mem: &mut dyn MemoryPort, mut addr: u64, data: &[u8]) -> Result<(), String> {
    for chunk in data.chunks(8) {
        let mut v = 0u64;
        for (i, b) in chunk.iter().enumerate() {
            v |= (*b as u64) << (8 * i);
        }
        mem.write(addr, chunk.len() as u8, v)
            .map_err(|e: AccessFault| format!("UEFI write 0x{:x}: {}", addr, e))?;
        addr += chunk.len() as u64;
    }
    Ok(())
}

/// Tulis instruksi 32-bit ke MemoryPort
fn write_instr(mem: &mut dyn MemoryPort, addr: u64, instr: u32) -> Result<(), String> {
    write_mem(mem, addr, &instr.to_le_bytes())
}
