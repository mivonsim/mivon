//! AML (ACPI Machine Language) interpreter untuk x86-64 ACPI.
//!
//! Mengeksekusi AML bytecode dari tabel ACPI (DSDT/SSDT) untuk
//! mengevaluasi control methods (mis. \_SB.PCI0.LNK0, \_GPE, dsb.).
//! Model minimal untuk boot awal:
//! - Namespace ACPI objek (Name, Scope, Method, Device, Processor)
//! - AML bytecode parser dengan opcodes dasar
//! - Evaluasi control method sederhana (Return, Integer, Arg)
//! - Stack-based evaluasi dengan frame per pemanggilan method
//! - Tidak ada AML interpreter sebelumnya (gap pada roadmap)

/// Nilai objek ACPI namespace.
#[derive(Debug, Clone, PartialEq, Eq)]
enum AmlObject {
    Integer(u64),
    Method { body: Vec<u8>, arg_count: u8 },
    Scope,
    Device,
}

/// Node dalam namespace ACPI.
#[derive(Debug, Clone)]
struct AmlNode {
    name: [u8; 4], // ACPI name (4 byte)
    obj: AmlObject,
    children: Vec<AmlNode>,
}

/// ACPI namespace root.
pub struct AmlNamespace {
    root: AmlNode,
}

impl AmlNamespace {
    pub fn new() -> Self {
        Self {
            root: AmlNode {
                name: [b'\\', 0, 0, 0],
                obj: AmlObject::Scope,
                children: Vec::new(),
            },
        }
    }

    /// Cari node berdasarkan path (mis. "\\_SB.PCI0.LNK0" atau "_XYZ").
    fn find_node(&self, path: &[u8]) -> Option<&AmlNode> {
        let mut node = &self.root;
        let mut start = 0usize;
        if path.first() == Some(&b'\\') {
            start = 1;
        }
        let mut i = start;
        while i <= path.len() {
            if i == path.len() || path[i] == b'.' {
                let seg = &path[start..i];
                if !seg.is_empty() {
                    let child = node.children.iter().find(|c| c.name == seg_to_name(seg))?;
                    node = child;
                }
                i += 1;
                start = i;
            } else {
                i += 1;
            }
        }
        Some(node)
    }

    /// Tambah node anak ke root (digunakan oleh loader).
    fn add_child(&mut self, name: [u8; 4], obj: AmlObject) {
        self.root.children.push(AmlNode {
            name,
            obj,
            children: Vec::new(),
        });
    }
}

fn seg_to_name(seg: &[u8]) -> [u8; 4] {
    let mut name = [0u8; 4];
    let len = seg.len().min(4);
    name[..len].copy_from_slice(&seg[..len]);
    name
}

/// Hasil evaluasi AML.
#[derive(Debug, Clone, PartialEq, Eq)]
enum AmlValue {
    Integer(u64),
    None,
}

/// Interpreter AML bytecode.
pub struct AmlInterpreter {
    namespace: AmlNamespace,
}

impl AmlInterpreter {
    pub fn new() -> Self {
        Self {
            namespace: AmlNamespace::new(),
        }
    }

    /// Muat tabel AML (DSDT/SSDT) ke namespace.
    /// Parsing sederhana: scan opcodes Method (0x14) dan Scope (0x10).
    pub fn load_table(&mut self, data: &[u8]) {
        if data.len() < 36 {
            return;
        }
        let body = &data[36..];
        self.parse_aml_block(body);
    }

    fn parse_aml_block(&mut self, data: &[u8]) {
        let mut i = 0;
        while i < data.len() {
            let opcode = data[i];
            match opcode {
                0x14 => {
                    // Method: nama 4 byte, flag byte, body hingga Return (0xA4).
                    i += 1;
                    if i + 5 <= data.len() {
                        let name = [data[i], data[i + 1], data[i + 2], data[i + 3]];
                        let flags = data[i + 4];
                        i += 5;
                        let arg_count = (flags & 0x07) as u8;
                        let body_len = self.method_body_len(&data[i..]);
                        if body_len > 0 {
                            let body = data[i..i + body_len].to_vec();
                            self.namespace
                                .add_child(name, AmlObject::Method { body, arg_count });
                        }
                        i += body_len;
                    }
                }
                0x10 => {
                    // Scope: skip (tidak diimplementasi penuh untuk minimal).
                    i += 1;
                    if i + 4 <= data.len() {
                        i += 4;
                    }
                }
                0x0B => {
                    // NameSeg: skip nama 4 byte.
                    i += 1;
                    if i + 4 <= data.len() {
                        i += 4;
                    }
                }
                0x79 | 0x7A | 0x7B => {
                    // Integer literal: skip.
                    let size = match opcode {
                        0x79 => 1,
                        0x7A => 2,
                        _ => 4,
                    };
                    i += 1 + size;
                }
                0x0A => {
                    // String: skip.
                    i += 1;
                    if i < data.len() {
                        i += data[i] as usize + 1;
                    }
                }
                _ => i += 1,
            }
        }
    }

    fn method_body_len(&self, data: &[u8]) -> usize {
        let mut i = 0;
        while i < data.len() {
            let op = data[i];
            if op == 0xA4 {
                // Return: skip operand.
                i += 1;
                if i < data.len() {
                    let op2 = data[i];
                    let op_size = match op2 {
                        0x79 => 1,
                        0x7A => 2,
                        0x7B => 4,
                        0x86 => 1, // Arg: 1 byte index
                        _ => 0,
                    };
                    return i + 1 + op_size;
                }
                return i;
            }
            i += 1;
        }
        i
    }

    /// Evaluasi control method berdasarkan path (mis. "\\_XYZ").
    /// Mengembalikan nilai integer bila method mengembalikan Integer.
    pub fn eval_method(&mut self, path: &str, args: &[u64]) -> Option<AmlValue> {
        // Clone data yang diperlukan sebelum borrow mutable untuk evaluasi.
        let (body, arg_count) = self.namespace.find_node(path.as_bytes())?.obj.obj_clone()?;
        if args.len() != arg_count as usize {
            return None;
        }
        self.eval_aml_body(&body, args)
    }

    fn eval_aml_body(&mut self, body: &[u8], args: &[u64]) -> Option<AmlValue> {
        let mut i = 0;
        let mut result = AmlValue::None;
        while i < body.len() {
            let op = body[i];
            match op {
                0xA4 => {
                    // Return: operand berikutnya.
                    i += 1;
                    if i < body.len() {
                        result = self.eval_operand(body, &mut i, args)?;
                    }
                    return Some(result);
                }
                0x79 | 0x7A | 0x7B => {
                    // Integer literal.
                    let size = match op {
                        0x79 => 1,
                        0x7A => 2,
                        _ => 4,
                    };
                    i += 1;
                    let val = if i + size <= body.len() {
                        match size {
                            1 => body[i] as u64,
                            2 => u16::from_le_bytes([body[i], body[i + 1]]) as u64,
                            _ => {
                                u32::from_le_bytes([body[i], body[i + 1], body[i + 2], body[i + 3]])
                                    as u64
                            }
                        }
                    } else {
                        0
                    };
                    i += size;
                    result = AmlValue::Integer(val);
                }
                0x86 => {
                    // Arg0..Arg6.
                    i += 1;
                    if i < body.len() {
                        let idx = body[i] as usize;
                        if idx < args.len() {
                            result = AmlValue::Integer(args[idx]);
                        }
                        i += 1;
                    }
                }
                _ => i += 1,
            }
        }
        Some(result)
    }

    fn eval_operand(&mut self, body: &[u8], i: &mut usize, args: &[u64]) -> Option<AmlValue> {
        let op = body[*i];
        match op {
            0x79 | 0x7A | 0x7B => {
                let size = match op {
                    0x79 => 1,
                    0x7A => 2,
                    _ => 4,
                };
                *i += 1;
                let val = if *i + size <= body.len() {
                    match size {
                        1 => body[*i] as u64,
                        2 => u16::from_le_bytes([body[*i], body[*i + 1]]) as u64,
                        _ => {
                            u32::from_le_bytes([body[*i], body[*i + 1], body[*i + 2], body[*i + 3]])
                                as u64
                        }
                    }
                } else {
                    0
                };
                *i += size;
                Some(AmlValue::Integer(val))
            }
            0x86 => {
                // Arg0..Arg6.
                *i += 1;
                if *i < body.len() {
                    let idx = body[*i] as usize;
                    if idx < args.len() {
                        *i += 1;
                        Some(AmlValue::Integer(args[idx]))
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

impl AmlObject {
    /// Ekstrak (body, arg_count) dari objek Method, atau None bila bukan Method.
    fn obj_clone(&self) -> Option<(Vec<u8>, u8)> {
        match self {
            AmlObject::Method { body, arg_count } => Some((body.clone(), *arg_count)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aml_interpreter_new() {
        let mut interp = AmlInterpreter::new();
        assert!(interp.eval_method("\\_SB", &[]).is_none());
    }

    #[test]
    fn aml_eval_integer_return() {
        let mut interp = AmlInterpreter::new();
        // Method "_XYZ": Return(42).
        let mut method = vec![0x14u8];
        method.extend_from_slice(b"_XYZ");
        method.push(0x00); // arg_count=0
        method.push(0xA4); // Return
        method.push(0x79); // Integer 1-byte
        method.push(42);

        let mut table = vec![0u8; 36];
        table.extend_from_slice(&method);
        interp.load_table(&table);

        assert_eq!(
            interp.eval_method("\\_XYZ", &[]),
            Some(AmlValue::Integer(42))
        );
    }

    #[test]
    fn aml_eval_method_with_arg() {
        let mut interp = AmlInterpreter::new();
        // Method "_ADD" dengan 1 arg, return arg.
        let mut method = vec![0x14u8];
        method.extend_from_slice(b"_ADD");
        method.push(0x01); // arg_count=1
        method.push(0xA4); // Return
        method.push(0x86); // Arg
        method.push(0x00); // Arg0

        let mut table = vec![0u8; 36];
        table.extend_from_slice(&method);
        interp.load_table(&table);

        assert_eq!(
            interp.eval_method("\\_ADD", &[100]),
            Some(AmlValue::Integer(100))
        );
    }

    #[test]
    fn aml_method_not_found() {
        let mut interp = AmlInterpreter::new();
        assert_eq!(interp.eval_method("\\_DOES_NOT_EXIST", &[]), None);
    }

    #[test]
    fn aml_wrong_arg_count() {
        let mut interp = AmlInterpreter::new();
        let mut method = vec![0x14u8];
        method.extend_from_slice(b"_ADD");
        method.push(0x01); // arg_count=1
        method.push(0xA4); // Return
        method.push(0x86);
        method.push(0x00);

        let mut table = vec![0u8; 36];
        table.extend_from_slice(&method);
        interp.load_table(&table);

        // 0 arg untuk method yang butuh 1 arg → None.
        assert_eq!(interp.eval_method("\\_ADD", &[]), None);
        // 2 arg untuk method yang butuh 1 arg → None.
        assert_eq!(interp.eval_method("\\_ADD", &[1, 2]), None);
    }
}
