//! Device Tree Blob (FDT) Generator — untuk Linux boot.
//!
//! Linux membutuhkan Device Tree untuk mengetahui hardware yang tersedia:
//! CPU, memory, interrupt controller, device MMIO, dll. Generator ini
//! membuat FDT (Flattened Device Tree) yang dapat dilewatkan ke kernel
//! lewat register a0 (RISC-V) atau boot parameter (x86).
//!
//! Format FDT: http://www.devicetree.org/

use std::collections::BTreeMap;
use std::io::{Write, Cursor};

/// Magic number FDT.
const FDT_MAGIC: u32 = 0xD00D_FEED;
/// Version FDT.
const FDT_VERSION: u32 = 17;
/// Last compatible version.
const FDT_LAST_COMPAT_VERSION: u32 = 16;

// FDT tags.
const FDT_BEGIN_NODE: u32 = 0x00000001;
const FDT_END_NODE: u32 = 0x00000002;
const FDT_PROP: u32 = 0x00000003;
const FDT_NOP: u32 = 0x00000004;
const FDT_END: u32 = 0x00000009;

/// Align ke 4 bytes.
fn align4(offset: usize) -> usize {
    (offset + 3) & !3
}

/// String table untuk FDT (strings disimpan sekaligus).
struct FdtStringTable {
    strings: Vec<String>,
    offsets: BTreeMap<String, u32>,
}

impl FdtStringTable {
    fn new() -> Self {
        Self {
            strings: Vec::new(),
            offsets: BTreeMap::new(),
        }
    }

    fn add(&mut self, s: &str) -> u32 {
        if let Some(&off) = self.offsets.get(s) {
            return off;
        }
        let off = self.strings.iter().map(|s| s.len() + 1).sum::<usize>() as u32;
        self.strings.push(s.to_string());
        self.offsets.insert(s.to_string(), off);
        off
    }

    fn into_bytes(self) -> Vec<u8> {
        let mut buf = Vec::new();
        for s in &self.strings {
            buf.extend_from_slice(s.as_bytes());
            buf.push(0); // Null terminator.
        }
        buf
    }
}

/// FDT Builder.
pub struct FdtBuilder {
    /// Strings table.
    strings: FdtStringTable,
    /// Struktur FDT (nodes dan props).
    structure: Vec<u8>,
    /// Current node depth (untuk pelacakan begin/end node).
    node_depth: usize,
    /// Root node phandle counter.
    phandle_counter: u32,
}

impl FdtBuilder {
    pub fn new() -> Self {
        Self {
            strings: FdtStringTable::new(),
            structure: Vec::new(),
            node_depth: 0,
            phandle_counter: 1,
        }
    }

    /// Begin node dengan nama.
    pub fn begin_node(&mut self, name: &str) {
        self.structure.extend_from_slice(&FDT_BEGIN_NODE.to_be_bytes());
        self.structure.extend_from_slice(name.as_bytes());
        self.structure.push(0); // Null terminator.
        // Align ke 4 bytes.
        let len = name.len() + 1;
        let padded = align4(len);
        for _ in len..padded {
            self.structure.push(0);
        }
        self.node_depth += 1;
    }

    /// End node.
    pub fn end_node(&mut self) {
        self.structure.extend_from_slice(&FDT_END_NODE.to_be_bytes());
        self.node_depth -= 1;
    }

    /// Tambah property dengan value u32.
    pub fn prop_u32(&mut self, name: &str, val: u32) {
        self.structure.extend_from_slice(&FDT_PROP.to_be_bytes());
        let str_off = self.strings.add(name);
        self.structure.extend_from_slice(&(4u32).to_be_bytes()); // len = 4.
        self.structure.extend_from_slice(&str_off.to_be_bytes());
        self.structure.extend_from_slice(&val.to_be_bytes());
        // Align.
        let padded = align4(8 + 4); // 4 (len) + 4 (str_off) + 4 (val).
        for _ in (8 + 4)..padded {
            self.structure.push(0);
        }
    }

    /// Tambah property dengan value u64.
    pub fn prop_u64(&mut self, name: &str, val: u64) {
        self.structure.extend_from_slice(&FDT_PROP.to_be_bytes());
        let str_off = self.strings.add(name);
        self.structure.extend_from_slice(&(8u32).to_be_bytes()); // len = 8.
        self.structure.extend_from_slice(&str_off.to_be_bytes());
        self.structure.extend_from_slice(&val.to_be_bytes());
        // Align.
        let padded = align4(8 + 8);
        for _ in (8 + 8)..padded {
            self.structure.push(0);
        }
    }

    /// Tambah property dengan string.
    pub fn prop_string(&mut self, name: &str, val: &str) {
        let val_off = self.strings.add(val);
        self.structure.extend_from_slice(&FDT_PROP.to_be_bytes());
        let str_off = self.strings.add(name);
        self.structure.extend_from_slice(&(4u32).to_be_bytes()); // len = 4.
        self.structure.extend_from_slice(&str_off.to_be_bytes());
        self.structure.extend_from_slice(&val_off.to_be_bytes());
        // Align.
        let padded = align4(8 + 4);
        for _ in (8 + 4)..padded {
            self.structure.push(0);
        }
    }

    /// Tambah property dengan array u32 (mis. ranges, reg).
    pub fn prop_u32_array(&mut self, name: &str, vals: &[u32]) {
        let len = vals.len() * 4;
        self.structure.extend_from_slice(&FDT_PROP.to_be_bytes());
        let str_off = self.strings.add(name);
        self.structure.extend_from_slice(&(len as u32).to_be_bytes());
        self.structure.extend_from_slice(&str_off.to_be_bytes());
        for val in vals {
            self.structure.extend_from_slice(&val.to_be_bytes());
        }
        // Align.
        let padded = align4(8 + len);
        for _ in (8 + len)..padded {
            self.structure.push(0);
        }
    }

    /// Tambah property dengan data mentah (mis. device_type, model).
    pub prop_raw(&mut self, name: &str, data: &[u8]) {
        self.structure.extend_from_slice(&FDT_PROP.to_be_bytes());
        let str_off = self.strings.add(name);
        self.structure.extend_from_slice(&(data.len() as u32).to_be_bytes());
        self.structure.extend_from_slice(&str_off.to_be_bytes());
        self.structure.extend_from_slice(data);
        // Align.
        let padded = align4(8 + data.len());
        for _ in (8 + data.len())..padded {
            self.structure.push(0);
        }
    }

    /// Tambah phandle property (auto-generate).
    pub fn prop_phandle(&mut self) -> u32 {
        let ph = self.phandle_counter;
        self.phandle_counter += 1;
        self.structure.extend_from_slice(&FDT_PROP.to_be_bytes());
        let str_off = self.strings.add("phandle");
        self.structure.extend_from_slice(&(4u32).to_be_bytes());
        self.structure.extend_from_slice(&str_off.to_be_bytes());
        self.structure.extend_from_slice(&ph.to_be_bytes());
        // Align.
        let padded = align4(12);
        for _ in 12..padded {
            self.structure.push(0);
        }
        ph
    }

    /// Finish FDT dan produce bytes.
    pub fn finish(mut self) -> Vec<u8> {
        // End token.
        self.structure.extend_from_slice(&FDT_END.to_be_bytes());

        // Align structure to 4 bytes.
        while self.structure.len() % 4 != 0 {
            self.structure.push(0);
        }

        let dt_struct = self.structure.clone();
        let dt_strings = self.strings.into_bytes();

        // Header.
        let mut buf = Vec::new();
        buf.extend_from_slice(&FDT_MAGIC.to_be_bytes());
        buf.extend_from_slice(&FDT_VERSION.to_be_bytes());
        buf.extend_from_slice(&FDT_LAST_COMPAT_VERSION.to_be_bytes());
        buf.extend_from_slice(&(self.structure.len() as u32).to_be_bytes()); // off_dt_struct.
        buf.extend_from_slice(&0u32.to_be_bytes()); // off_dt_strings (will fix below).
        buf.extend_from_slice(&0u32.to_be_bytes()); // off_dt_mem_rsvmap (no reservation).
        buf.extend_from_slice(&0u32.to_be_bytes()); // off_dt_struct (redo? no, this is version 17).

        // Actually for version 17:
        // off_dt_struct, off_dt_strings, off_dt_mem_rsvmap, off_dt_struct (again? no).
        // Let me just use the standard layout:
        // 0: magic
        // 4: totalsize
        // 8: off_dt_struct
        // 12: off_dt_strings
        // 16: off_dt_mem_rsvmap
        // 20: version
        // 24: last_comp_version
        // 28: boot_cpuid_phys
        // 32: size_dt_strings
        // 36: size_dt_struct

        // Let me rewrite the header properly.
        buf.clear();
        buf.extend_from_slice(&FDT_MAGIC.to_be_bytes());
        // totalsize (fill later).
        buf.extend_from_slice(&0u32.to_be_bytes());
        buf.extend_from_slice(&(28u32).to_be_bytes()); // off_dt_struct = header size.
        buf.extend_from_slice(&((28 + dt_struct.len()) as u32).to_be_bytes()); // off_dt_strings.
        buf.extend_from_slice(&0u32.to_be_bytes()); // off_dt_mem_rsvmap (none).
        buf.extend_from_slice(&FDT_VERSION.to_be_bytes());
        buf.extend_from_slice(&FDT_LAST_COMPAT_VERSION.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes()); // boot_cpuid_phys.
        buf.extend_from_slice(&(dt_strings.len() as u32).to_be_bytes()); // size_dt_strings.
        buf.extend_from_slice(&(dt_struct.len() as u32).to_be_bytes()); // size_dt_struct.

        // Append structure.
        buf.extend_from_slice(&dt_struct);
        // Append strings.
        buf.extend_from_slice(&dt_strings);

        // Fill totalsize.
        let total = buf.len() as u32;
        buf[4..8].copy_from_slice(&total.to_be_bytes());

        buf
    }
}

impl Default for FdtBuilder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fdt_basic_structure() {
        let mut fdt = FdtBuilder::new();
        fdt.begin_node("/");
        fdt.prop_string("model", "mivon-vm");
        fdt.prop_u32("#address-cells", 2);
        fdt.prop_u32("#size-cells", 2);
        fdt.end_node();
        fdt.begin_node("cpu@0");
        fdt.prop_string("device_type", "cpu");
        fdt.prop_u32("reg", 0);
        fdt.end_node();
        let dtb = fdt.finish();
        assert!(dtb.len() > 0);
        // Check magic.
        assert_eq!(u32::from_be_bytes([dtb[0], dtb[1], dtb[2], dtb[3]]), FDT_MAGIC);
        // Check END token at end.
        assert_eq!(dtb.len() % 4, 0);
    }

    #[test]
    fn fdt_memory_node() {
        let mut fdt = FdtBuilder::new();
        fdt.begin_node("/");
        fdt.begin_node("memory@0x80000000");
        fdt.prop_string("device_type", "memory");
        fdt.prop_u64("reg", 0x8000_0000);
        fdt.prop_u64("size", 0x1000_0000);
        fdt.end_node();
        fdt.end_node();
        let dtb = fdt.finish();
        assert!(dtb.len() > 0);
    }
}
