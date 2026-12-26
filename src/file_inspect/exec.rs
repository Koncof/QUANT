//! Safe read-only ELF (32/64, LE/BE) and PE (PE32/PE32+) executable header,
//! section and import inspector. Strictly bounds-checked against crafted files.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.

const MAX_SECTIONS: usize = 256;
const MAX_IMPORTS: usize = 512;

fn u16_at(d: &[u8], off: usize, le: bool) -> Option<u16> {
    let b = d.get(off..off.checked_add(2)?)?;
    Some(if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) })
}
fn u32_at(d: &[u8], off: usize, le: bool) -> Option<u32> {
    let b = d.get(off..off.checked_add(4)?)?;
    Some(if le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) })
}
fn u64_at(d: &[u8], off: usize, le: bool) -> Option<u64> {
    let b = d.get(off..off.checked_add(8)?)?;
    let mut arr = [0u8; 8];
    arr.copy_from_slice(b);
    Some(if le { u64::from_le_bytes(arr) } else { u64::from_be_bytes(arr) })
}

fn cstr_at(d: &[u8], off: usize, max_len: usize) -> String {
    let Some(slice) = d.get(off..) else { return String::new() };
    let end = slice.iter().take(max_len).position(|&b| b == 0).unwrap_or(slice.len().min(max_len));
    String::from_utf8_lossy(&slice[..end]).into_owned()
}

pub fn inspect_executable(data: &[u8]) -> Result<String, String> {
    if data.is_empty() {
        return Err(crate::form::tell("Soubor je prázdný.", "The file is empty.").into());
    }
    if data.starts_with(b"\x7fELF") {
        return inspect_elf(data);
    }
    if data.starts_with(b"MZ") {
        return inspect_pe(data);
    }
    if data.len() >= 4 {
        let m = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
        if matches!(m, 0xfeedface | 0xfeedfacf | 0xcefaedfe | 0xcffaedfe) {
            return Err(crate::form::tell("Soubor je Mach-O (macOS), podporovány jsou ELF a PE.", "This is a Mach-O file (macOS), only ELF and PE are supported.").into());
        }
    }
    Err(crate::form::tell("Soubor nevypadá jako spustitelný ELF ani PE (Windows EXE/DLL).", "This does not look like an ELF or PE (Windows EXE/DLL) file.").into())
}

fn elf_machine(m: u16) -> &'static str {
    match m {
        3 => "x86 (32-bit)",
        8 => "MIPS",
        40 => "ARM",
        62 => "x86-64",
        183 => "AArch64 (ARM64)",
        243 => "RISC-V",
        _ => crate::form::tell("Jiná architektura", "Another architecture"),
    }
}

fn inspect_elf(d: &[u8]) -> Result<String, String> {
    if d.len() < 52 {
        return Err(crate::form::tell("Poškozený ELF (kratší než hlavička).", "The program file is damaged.").into());
    }
    let class = d[4];
    let endian = d[5];
    let is64 = match class { 1 => false, 2 => true, _ => return Err(crate::form::tell("Neplatná třída ELF (očekáváno 32/64 bit).", "The program file is damaged.").into()) };
    let le = match endian { 1 => true, 2 => false, _ => return Err(crate::form::tell("Neplatné řazení bajtů ELF.", "The program file is damaged.").into()) };
    if is64 && d.len() < 64 {
        return Err(crate::form::tell("Poškozený 64bitový ELF.", "The program file is damaged.").into());
    }

    let e_type = u16_at(d, 16, le).ok_or(crate::form::tell("Chybí e_type", "The program file is damaged."))?;
    let e_machine = u16_at(d, 18, le).ok_or(crate::form::tell("Chybí e_machine", "The program file is damaged."))?;
    let (entry, phoff, shoff, phentsize, phnum, shentsize, shnum, shstrndx) = if is64 {
        (
            u64_at(d, 24, le).ok_or(crate::form::tell("Chybí entry", "The program file is damaged."))?,
            u64_at(d, 32, le).ok_or(crate::form::tell("Chybí phoff", "The program file is damaged."))?,
            u64_at(d, 40, le).ok_or(crate::form::tell("Chybí shoff", "The program file is damaged."))?,
            u16_at(d, 54, le).ok_or(crate::form::tell("Chybí phentsize", "The program file is damaged."))? as usize,
            u16_at(d, 56, le).ok_or(crate::form::tell("Chybí phnum", "The program file is damaged."))? as usize,
            u16_at(d, 58, le).ok_or(crate::form::tell("Chybí shentsize", "The program file is damaged."))? as usize,
            u16_at(d, 60, le).ok_or(crate::form::tell("Chybí shnum", "The program file is damaged."))? as usize,
            u16_at(d, 62, le).ok_or(crate::form::tell("Chybí shstrndx", "The program file is damaged."))? as usize,
        )
    } else {
        (
            u64::from(u32_at(d, 24, le).ok_or(crate::form::tell("Chybí entry", "The program file is damaged."))?),
            u64::from(u32_at(d, 28, le).ok_or(crate::form::tell("Chybí phoff", "The program file is damaged."))?),
            u64::from(u32_at(d, 32, le).ok_or(crate::form::tell("Chybí shoff", "The program file is damaged."))?),
            u16_at(d, 42, le).ok_or(crate::form::tell("Chybí phentsize", "The program file is damaged."))? as usize,
            u16_at(d, 44, le).ok_or(crate::form::tell("Chybí phnum", "The program file is damaged."))? as usize,
            u16_at(d, 46, le).ok_or(crate::form::tell("Chybí shentsize", "The program file is damaged."))? as usize,
            u16_at(d, 48, le).ok_or(crate::form::tell("Chybí shnum", "The program file is damaged."))? as usize,
            u16_at(d, 50, le).ok_or(crate::form::tell("Chybí shstrndx", "The program file is damaged."))? as usize,
        )
    };

    let type_lbl = match e_type {
        1 => "REL (object)",
        2 => "EXEC (executable)",
        3 => "DYN (shared/PIE)",
        4 => "CORE (core dump)",
        _ => "Unknown",
    };

    let mut out = vec![
        crate::form::told!("Formát: ELF {}", "Format: ELF {}", if is64 { "64-bit" } else { "32-bit" }),
        format!("Endian: {}", if le { "Little-Endian" } else { "Big-Endian" }),
        crate::form::told!("Typ: {type_lbl} ({e_type})", "Type: {type_lbl} ({e_type})"),
        crate::form::told!("Architektura: {} ({e_machine})", "Architecture: {} ({e_machine})", elf_machine(e_machine)),
        crate::form::told!("Vstupní bod: 0x{entry:x}", "Entry point: 0x{entry:x}"),
    ];

    // Check GNU_STACK (NX) & GNU_RELRO & interpreter from program headers
    let min_ph = if is64 { 56 } else { 32 };
    let mut nx_note = crate::form::tell("neznámo", "unknown");
    let mut relro = false;
    let mut interp = None;
    if phentsize >= min_ph && phoff > 0 {
        for i in 0..phnum.min(MAX_SECTIONS) {
            let Some(off) = (phoff as usize).checked_add(i.saturating_mul(phentsize)) else { break };
            let Some(pt) = u32_at(d, off, le) else { break };
            if pt == 0x6474_e551 {
                let flags = if is64 { u32_at(d, off + 4, le) } else { u32_at(d, off + 24, le) }.unwrap_or(0);
                nx_note = if (flags & 1) == 0 { crate::form::tell("NX zapnuto (zásobník není spustitelný)", "NX on (the stack can't run code)") } else { crate::form::tell("VAROVÁNÍ: zásobník je spustitelný (RWE)!", "WARNING: the stack can run code (RWE)!") };
            } else if pt == 0x6474_e552 {
                relro = true;
            } else if pt == 3 {
                let (p_off, p_sz) = if is64 {
                    (u64_at(d, off + 8, le).unwrap_or(0) as usize, u64_at(d, off + 32, le).unwrap_or(0) as usize)
                } else {
                    (u32_at(d, off + 4, le).unwrap_or(0) as usize, u32_at(d, off + 16, le).unwrap_or(0) as usize)
                };
                if let Some(end) = p_off.checked_add(p_sz.min(256)) && end <= d.len() {
                    interp = Some(cstr_at(d, p_off, p_sz.min(256)));
                }
            }
        }
    }
    if let Some(i) = interp { out.push(format!("Interpret (loader): {i}")); }
    out.push(crate::form::told!("Ochrany: {nx_note}; RELRO: {}", "Protections: {nx_note}; RELRO: {}", if relro { crate::form::tell("ano", "yes") } else { crate::form::tell("ne", "no") }));

    // Section headers
    let min_sh = if is64 { 64 } else { 40 };
    if shentsize >= min_sh && shoff > 0 && shnum > 0 {
        let strtab_off = if shstrndx < shnum && let Some(soff) = (shoff as usize).checked_add(shstrndx.saturating_mul(shentsize)) {
            if is64 { u64_at(d, soff + 24, le) } else { u32_at(d, soff + 16, le).map(u64::from) }.unwrap_or(0) as usize
        } else {
            0
        };
        out.push(crate::form::told!("\n=== Sekce ({}) ===", "\n=== Sections ({}) ===", shnum.min(MAX_SECTIONS)));
        for i in 0..shnum.min(MAX_SECTIONS) {
            let Some(off) = (shoff as usize).checked_add(i.saturating_mul(shentsize)) else { break };
            let Some(name_off) = u32_at(d, off, le) else { break };
            let sh_type = u32_at(d, off + 4, le).unwrap_or(0);
            let (sh_addr, sh_size) = if is64 {
                (u64_at(d, off + 16, le).unwrap_or(0), u64_at(d, off + 32, le).unwrap_or(0))
            } else {
                (u64::from(u32_at(d, off + 12, le).unwrap_or(0)), u64::from(u32_at(d, off + 20, le).unwrap_or(0)))
            };
            let name = if strtab_off > 0 { cstr_at(d, strtab_off.saturating_add(name_off as usize), 64) } else { String::new() };
            out.push(crate::form::told!("[{i:02}] {:<20} typ={sh_type:<3} addr=0x{sh_addr:x} vel={sh_size} B", "[{i:02}] {:<20} type={sh_type:<3} addr=0x{sh_addr:x} size={sh_size} B", if name.is_empty() { "-" } else { &name }));
        }
    }
    Ok(out.join("\n"))
}

fn pe_machine(m: u16) -> &'static str {
    match m {
        0x014c => "x86 (i386)",
        0x8664 => "x86-64 (AMD64)",
        0x01c0 | 0x01c4 => "ARM",
        0xaa64 => "ARM64",
        _ => crate::form::tell("Jiná architektura", "Another architecture"),
    }
}

fn inspect_pe(d: &[u8]) -> Result<String, String> {
    let pe_off = u32_at(d, 0x3C, true).ok_or(crate::form::tell("Poškozená MZ hlavička.", "The program file is damaged."))? as usize;
    if d.get(pe_off..pe_off.checked_add(4).unwrap_or(0)) != Some(b"PE\0\0") {
        return Err(crate::form::tell("Chybí podpis PE\\0\\0 (může jít o DOS program bez PE hlavičky).", "The PE\\0\\0 signature is missing (this may be a DOS program).").into());
    }
    let coff = pe_off.saturating_add(4);
    if d.len() < coff.saturating_add(20) {
        return Err(crate::form::tell("Neúplná COFF hlavička PE.", "The program file is damaged.").into());
    }
    let machine = u16_at(d, coff, true).ok_or(crate::form::tell("Chybí machine", "The program file is damaged."))?;
    let num_sec = u16_at(d, coff + 2, true).ok_or(crate::form::tell("Chybí sections", "The program file is damaged."))? as usize;
    let timestamp = u32_at(d, coff + 4, true).unwrap_or(0);
    let opt_sz = u16_at(d, coff + 16, true).ok_or(crate::form::tell("Chybí opt_size", "The program file is damaged."))? as usize;
    let chars = u16_at(d, coff + 18, true).unwrap_or(0);
    let opt = coff + 20;
    let magic = u16_at(d, opt, true).unwrap_or(0);
    let is_pe64 = magic == 0x20b;

    let entry = u32_at(d, opt + 16, true).unwrap_or(0);
    let subsystem = if opt_sz >= 70 { u16_at(d, opt + 68, true).unwrap_or(0) } else { 0 };
    let dll_chars = if opt_sz >= 72 { u16_at(d, opt + 70, true).unwrap_or(0) } else { 0 };
    let sub_lbl = match subsystem {
        1 => "Native/Driver",
        2 => "Windows GUI",
        3 => "Windows Console",
        _ => "Other",
    };

    let mut out = vec![
        crate::form::told!("Formát: {}", "Format: {}", if is_pe64 { "PE32+ (64-bit)" } else if magic == 0x10b { "PE32 (32-bit)" } else { crate::form::tell("PE (neznámý magic)", "PE (unknown magic)") }),
        crate::form::told!("Typ: {}", "Type: {}", if (chars & 0x2000) != 0 { crate::form::tell("DLL knihovna", "DLL library") } else { "EXE program" }),
        crate::form::told!("Architektura: {} (0x{machine:04x})", "Architecture: {} (0x{machine:04x})", pe_machine(machine)),
        crate::form::told!("Subsystém: {sub_lbl}", "Subsystem: {sub_lbl}"),
        crate::form::told!("Vstupní bod RVA: 0x{entry:x}", "Entry point RVA: 0x{entry:x}"),
        crate::form::told!("Časové razítko COFF: {timestamp}", "COFF time stamp: {timestamp}"),
        crate::form::told!(
            "Ochrany: ASLR={}, DEP/NX={}, CFG={}", "Protections: ASLR={}, DEP/NX={}, CFG={}",
            if (dll_chars & 0x0040) != 0 { crate::form::tell("ano", "yes") } else { crate::form::tell("ne", "no") },
            if (dll_chars & 0x0100) != 0 { crate::form::tell("ano", "yes") } else { crate::form::tell("ne", "no") },
            if (dll_chars & 0x4000) != 0 { crate::form::tell("ano", "yes") } else { crate::form::tell("ne", "no") }
        ),
    ];

    let sec_start = opt.saturating_add(opt_sz);
    let mut sections: Vec<(u32, u32, u32)> = Vec::new();
    out.push(crate::form::told!("\n=== Sekce ({}) ===", "\n=== Sections ({}) ===", num_sec.min(MAX_SECTIONS)));
    for i in 0..num_sec.min(MAX_SECTIONS) {
        let Some(off) = sec_start.checked_add(i.saturating_mul(40)) else { break };
        let Some(raw) = d.get(off..off.saturating_add(40)) else { break };
        let name = cstr_at(raw, 0, 8);
        let vsize = u32_at(raw, 8, true).unwrap_or(0);
        let vaddr = u32_at(raw, 12, true).unwrap_or(0);
        let rsize = u32_at(raw, 16, true).unwrap_or(0);
        let rptr = u32_at(raw, 20, true).unwrap_or(0);
        sections.push((vaddr, vsize.max(rsize), rptr));
        out.push(crate::form::told!("[{i:02}] {:<8} VA=0x{vaddr:x} vel_virt={vsize} B vel_raw={rsize} B", "[{i:02}] {:<8} VA=0x{vaddr:x} size_virt={vsize} B size_raw={rsize} B", if name.is_empty() { "-" } else { &name }));
    }

    let rva_to_off = |rva: u32| -> Option<usize> {
        for &(va, sz, rp) in &sections {
            if rva >= va && rva < va.saturating_add(sz) {
                return Some(rp.saturating_add(rva - va) as usize);
            }
        }
        None
    };

    // Import Directory DLL names (index 1 in DataDirectory)
    let dd_off = if is_pe64 { opt + 112 } else { opt + 96 };
    if opt_sz >= if is_pe64 { 128 } else { 112 }
        && let Some(imp_rva) = u32_at(d, dd_off + 8, true)
        && imp_rva > 0
        && let Some(mut off) = rva_to_off(imp_rva)
    {
        let mut dlls = Vec::new();
        for _ in 0..MAX_IMPORTS {
            let Some(name_rva) = u32_at(d, off + 12, true) else { break };
            if name_rva == 0 {
                break;
            }
            if let Some(noff) = rva_to_off(name_rva) {
                let nm = cstr_at(d, noff, 128);
                if !nm.is_empty() {
                    dlls.push(nm);
                }
            }
            off = off.saturating_add(20);
        }
        if !dlls.is_empty() {
            out.push(crate::form::told!("\n=== Importované DLL ({}) ===", "\n=== Imported DLLs ({}) ===", dlls.len()));
            out.extend(dlls);
        }
    }
    Ok(out.join("\n"))
}
