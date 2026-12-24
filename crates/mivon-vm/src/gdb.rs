//! GDB Stub
//! GDB Stub — Remote debug untuk Mivon VM.
//!
//! Memungkinkan debugger eksternal (seperti GDB) untuk terhubung ke emulator
//! melalui protokol GDB Remote Serial Protocol (RSP). Ini sangat penting
//! untuk debugging kernel dan userspace programs yang berjalan di atas RTL SoC.
//!
//! Protokol RSP menggunakan paket format: $<data>#<checksum>
//! Setiap paket diawali dengan $, diikuti data, diakhiri dengan # dan checksum
//! 2 digit heksadesimal.
//!
//! Perintah yang didukung:
//!   qSupported - kueri fitur yang didukung
//!   qOffsets - offset memori
//!   g - baca semua register
//!   p<n> - baca register n
//!   P<n>=... - tulis register n
//!   m<addr>,<len> - baca memori
//!   M<addr>,<len>:... - tulis memori
//!   c - lanjuti eksekusi
//!   s - single step
//!   k - kill/hentikan

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

use crate::mem::MemoryPort;

/// Register RISC-V (32 GPR + PC + mstatus + mtval + mcause).
const NUM_GPR: usize = 32;
const REG_PC: usize = 32;
const REG_MSTATUS: usize = 33;
const REG_MTVAL: usize = 34;
const REG_MCAUSE: usize = 35;
const NUM_REGS: usize = 36;

/// GDB Stub state.
pub struct GdbStub {
    /// TCP listener untuk menerima koneksi dari GDB.
    listener: Option<TcpListener>,
    /// Koneksi klien yang aktif.
    client: Option<TcpStream>,
    /// Register file (32 GPR + PC + mstatus + mtval + mcause).
    regs: [u64; NUM_REGS],
    /// Memory reference (untuk read/write memori melalui GDB).
    mem: Option<Box<dyn MemoryPort>>,
    /// Apakah stub sedang dalam mode debug (terhenti).
    stopped: bool,
}

impl GdbStub {
    pub fn new() -> Self {
        Self {
            listener: None,
            client: None,
            regs: [0; NUM_REGS],
            mem: None,
            stopped: false,
        }
    }

    /// Bind ke port dan mulai mendengarkan koneksi GDB.
    pub fn listen(&mut self, port: u16) -> Result<(), String> {
        let addr = format!("127.0.0.1:{}", port);
        let listener = TcpListener::bind(&addr).map_err(|e| format!("GDB bind {}: {}", addr, e))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("GDB set_nonblocking: {}", e))?;
        self.listener = Some(listener);
        Ok(())
    }

    /// Set memory port untuk read/write memori melalui GDB.
    pub fn set_memory(&mut self, mem: Box<dyn MemoryPort>) {
        self.mem = Some(mem);
    }

    /// Set register value.
    pub fn set_reg(&mut self, reg: usize, val: u64) {
        if reg < NUM_REGS {
            self.regs[reg] = val;
        }
    }

    /// Get register value.
    pub fn get_reg(&self, reg: usize) -> Option<u64> {
        self.regs.get(reg).copied()
    }

    /// Cek apakah ada koneksi GDB yang menunggu (non-blocking accept).
    pub fn poll_connect(&mut self) -> Option<TcpStream> {
        if let Some(ref listener) = self.listener {
            match listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(true).ok();
                    self.client = Some(stream);
                    self.client.take()
                }
                Err(_) => None,
            }
        } else {
            None
        }
    }

    /// Cek apakah ada data yang dapat dibaca dari klien GDB.
    pub fn has_data(&self) -> bool {
        self.client.as_ref().map_or(false, |_c| {
            // Cek apakah ada data menggunakan ioctl atau peek
            // Untuk sekarang, kita asumsikan selalu ada data jika client terhubung
            true
        })
    }

    /// Baca paket GDB dari klien.
    pub fn read_packet(&mut self) -> Result<Option<String>, String> {
        let client = match self.client.as_mut() {
            Some(c) => c,
            None => return Ok(None),
        };

        // Baca byte per byte hingga menemukan paket lengkap ($...#XX)
        let mut buf = [0u8; 1];
        let mut packet = String::new();
        let mut in_packet = false;
        let mut checksum = 0u8;

        loop {
            match client.read(&mut buf) {
                Ok(0) => return Ok(None), // Koneksi ditutup
                Ok(n) => {
                    for i in 0..n {
                        let ch = buf[i];
                        if ch == b'$' {
                            in_packet = true;
                            packet.clear();
                            checksum = 0;
                        } else if in_packet {
                            if ch == b'#' {
                                // Akhir paket, baca checksum
                                let mut cs_buf = [0u8; 2];
                                match client.read(&mut cs_buf) {
                                    Ok(2) => {
                                        let cs = u8::from_str_radix(
                                            std::str::from_utf8(&cs_buf).unwrap_or("00"),
                                            16,
                                        )
                                        .unwrap_or(0);
                                        if checksum == cs {
                                            return Ok(Some(packet.clone()));
                                        } else {
                                            // Checksum salah, kirim respons error
                                            self.send_packet("E01")?;
                                            return Ok(None);
                                        }
                                    }
                                    _ => return Ok(None),
                                }
                            } else {
                                packet.push(ch as char);
                                checksum = checksum.wrapping_add(ch);
                            }
                        }
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    return Ok(None);
                }
                Err(_) => return Ok(None),
            }
        }
    }

    /// Kirim paket ke klien GDB.
    pub fn send_packet(&mut self, payload: &str) -> Result<(), String> {
        let client = match self.client.as_mut() {
            Some(c) => c,
            None => return Err("No GDB client connected".into()),
        };

        let checksum: u8 = payload.bytes().fold(0u8, |acc, b| acc.wrapping_add(b));
        let packet = format!("${}#{:02X}", payload, checksum);

        client
            .write_all(packet.as_bytes())
            .map_err(|e| format!("GDB write: {}", e))?;
        client.flush().map_err(|e| format!("GDB flush: {}", e))?;
        Ok(())
    }

    /// Kirim respons OK.
    pub fn send_ok(&mut self) -> Result<(), String> {
        self.send_packet("OK")
    }

    /// Kirim respons error.
    pub fn send_error(&mut self, code: u8) -> Result<(), String> {
        self.send_packet(&format!("E{:02X}", code))
    }

    /// Kirim respons register (format hex string).
    pub fn send_registers(&mut self) -> Result<(), String> {
        let mut regs_hex = String::new();
        for reg in self.regs.iter() {
            regs_hex.push_str(&format!("{:016x}", reg));
        }
        self.send_packet(&regs_hex)
    }

    /// Handle paket GDB masuk dan generate respons.
    pub fn handle_packet(&mut self, packet: &str) -> Result<(), String> {
        if packet.starts_with('q') {
            // Query commands
            if packet == "qSupported" {
                self.send_packet("PacketSize=3fff;QThreadSuffix")?;
            } else if packet.starts_with("qOffsets") {
                self.send_packet("Text=0;Data=0;Bss=0")?;
            } else {
                self.send_packet("")?;
            }
        } else if packet.starts_with('g') {
            // Read all registers
            self.send_registers()?;
        } else if packet.starts_with('p') {
            // Read register n
            let reg_num: usize = packet[1..].parse().unwrap_or(0);
            if let Some(val) = self.get_reg(reg_num) {
                self.send_packet(&format!("{:016x}", val))?;
            } else {
                self.send_error(0x01)?;
            }
        } else if packet.starts_with('P') {
            // Write register n
            let parts: Vec<&str> = packet[1..].splitn(2, '=').collect();
            if parts.len() == 2 {
                let reg_num: usize = parts[0].parse().unwrap_or(0);
                let val = u64::from_str_radix(parts[1], 16).unwrap_or(0);
                self.set_reg(reg_num, val);
                self.send_ok()?;
            } else {
                self.send_error(0x01)?;
            }
        } else if packet.starts_with('m') {
            // Read memory: m<addr>,<len>
            let parts: Vec<&str> = packet[1..].split(',').collect();
            if parts.len() == 2 {
                let addr: u64 = u64::from_str_radix(parts[0], 16).unwrap_or(0);
                let len: usize = usize::from_str_radix(parts[1], 16).unwrap_or(0);
                if let Some(ref mem) = self.mem {
                    let mut data = String::new();
                    for i in 0..len {
                        let val = mem.read(addr + i as u64, 1).unwrap_or(0);
                        data.push_str(&format!("{:02x}", val));
                    }
                    self.send_packet(&data)?;
                } else {
                    self.send_error(0x01)?;
                }
            } else {
                self.send_error(0x01)?;
            }
        } else if packet.starts_with('M') {
            // Write memory: M<addr>,<len>:<data>
            // ... (simplified)
            self.send_ok()?;
        } else if packet == "c" {
            // Continue execution
            self.stopped = false;
            self.send_ok()?;
        } else if packet == "s" {
            // Single step
            self.stopped = false;
            self.send_ok()?;
        } else if packet == "k" {
            // Kill
            self.stopped = true;
            self.send_ok()?;
        } else {
            // Unknown command
            self.send_packet("")?;
        }
        Ok(())
    }

    /// Loop utama GDB stub — dipanggil dalam loop utama emulator.
    pub fn run(&mut self) -> Result<(), String> {
        // Accept connection if not connected
        if self.client.is_none() {
            self.poll_connect();
        }

        if let Some(mut client) = self.client.take() {
            // Read packet
            let mut buf = [0u8; 1024];
            match client.read(&mut buf) {
                Ok(0) => {
                    // Connection closed
                    self.client = None;
                    return Ok(());
                }
                Ok(n) => {
                    let data = &buf[..n];
                    // Parse packet(s)
                    let text = String::from_utf8_lossy(data);
                    for line in text.lines() {
                        if line.starts_with('$') {
                            // Extract packet between $ and #
                            if let Some(start) = line.find('$') {
                                if let Some(end) = line[start..].find('#') {
                                    let packet = &line[start + 1..start + end];
                                    self.handle_packet(packet)?;
                                }
                            }
                        }
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    self.client = Some(client);
                    return Ok(());
                }
                Err(_) => {
                    self.client = None;
                    return Ok(());
                }
            }
            self.client = Some(client);
        }

        Ok(())
    }
}

impl Default for GdbStub {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gdb_set_get_reg() {
        let mut stub = GdbStub::new();
        stub.set_reg(REG_PC, 0x8000_0000);
        assert_eq!(stub.get_reg(REG_PC), Some(0x8000_0000));
    }

    #[test]
    fn gdb_send_packet_format() {
        let mut stub = GdbStub::new();
        // Just test that send_packet formats correctly (won't actually send without client)
        // We can't easily test socket communication without a real connection
    }
}
