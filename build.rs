use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=build.rs");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if target_os != "windows" || target_arch != "x86_64" {
        return;
    }

    let ico_bytes = fs::read("assets/app.ico").expect("Failed to read assets/app.ico");
    let coff_bytes = build_icon_coff_x64(&ico_bytes).expect("Invalid assets/app.ico");

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let obj_path = out_dir.join("app_icon.o");
    fs::write(&obj_path, coff_bytes).expect("Failed to write app_icon.o");

    println!("cargo:rustc-link-arg={}", obj_path.display());
}

struct IcoFrame {
    dir_prefix_12: [u8; 12],
    data: Vec<u8>,
}

fn parse_ico(ico: &[u8]) -> Result<Vec<IcoFrame>, String> {
    if ico.len() < 6 {
        return Err("ICO too short".into());
    }
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let kind = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    if reserved != 0 || kind != 1 || count == 0 {
        return Err("Invalid ICO header".into());
    }
    if ico.len() < 6 + count * 16 {
        return Err("ICO directory truncated".into());
    }

    let mut frames = Vec::with_capacity(count);
    for i in 0..count {
        let base = 6 + i * 16;
        let mut prefix = [0u8; 12];
        prefix.copy_from_slice(&ico[base..base + 12]);
        let size = u32::from_le_bytes([ico[base + 8], ico[base + 9], ico[base + 10], ico[base + 11]]) as usize;
        let offset = u32::from_le_bytes([ico[base + 12], ico[base + 13], ico[base + 14], ico[base + 15]]) as usize;
        if offset + size > ico.len() {
            return Err("ICO frame out of bounds".into());
        }
        frames.push(IcoFrame {
            dir_prefix_12: prefix,
            data: ico[offset..offset + size].to_vec(),
        });
    }
    Ok(frames)
}

/// Emits a standard x86_64 Windows COFF object containing `.rsrc` with:
/// - RT_ICON (3): IDs 1..=N
/// - RT_GROUP_ICON (14): ID 1
fn build_icon_coff_x64(ico: &[u8]) -> Result<Vec<u8>, String> {
    let frames = parse_ico(ico)?;
    let n = frames.len();

    // Build RT_GROUP_ICON payload (GRPICONDIR + N * GRPICONDIRENTRY)
    let mut grp = Vec::with_capacity(6 + n * 14);
    grp.extend_from_slice(&0u16.to_le_bytes());
    grp.extend_from_slice(&1u16.to_le_bytes());
    grp.extend_from_slice(&(n as u16).to_le_bytes());
    for (i, f) in frames.iter().enumerate() {
        grp.extend_from_slice(&f.dir_prefix_12);
        grp.extend_from_slice(&((i + 1) as u16).to_le_bytes());
    }

    // Compute exact section-relative offsets inside `.rsrc`
    // Level 1: Root dir (16 + 2*8 = 32 bytes)
    let off_type3_dir = 32usize;
    let size_type3_dir = 16 + n * 8;
    let off_type14_dir = off_type3_dir + size_type3_dir;
    let size_type14_dir = 16 + 8;

    // Level 3: N lang dirs for RT_ICON + 1 lang dir for RT_GROUP_ICON (each 24 bytes)
    let off_lang_dirs = off_type14_dir + size_type14_dir;
    let off_data_entries = off_lang_dirs + (n + 1) * 24;
    let off_payloads_start = align4(off_data_entries + (n + 1) * 16);

    // Precompute payload offsets
    let mut payload_offsets = Vec::with_capacity(n + 1);
    let mut cur_pay = off_payloads_start;
    for f in &frames {
        payload_offsets.push((cur_pay, f.data.len()));
        cur_pay = align4(cur_pay + f.data.len());
    }
    payload_offsets.push((cur_pay, grp.len()));
    let total_rsrc_size = align4(cur_pay + grp.len());

    let mut rsrc = Vec::with_capacity(total_rsrc_size);

    // Level 1: Root directory (2 ID entries: 3 = RT_ICON, 14 = RT_GROUP_ICON)
    push_dir_header(&mut rsrc, 2);
    push_dir_entry(&mut rsrc, 3, 0x8000_0000 | (off_type3_dir as u32));
    push_dir_entry(&mut rsrc, 14, 0x8000_0000 | (off_type14_dir as u32));
    debug_assert_eq!(rsrc.len(), off_type3_dir);

    // Level 2a: RT_ICON directory (IDs 1..=N)
    push_dir_header(&mut rsrc, n as u16);
    for i in 0..n {
        let lang_off = off_lang_dirs + i * 24;
        push_dir_entry(&mut rsrc, (i + 1) as u32, 0x8000_0000 | (lang_off as u32));
    }
    debug_assert_eq!(rsrc.len(), off_type14_dir);

    // Level 2b: RT_GROUP_ICON directory (ID 1)
    push_dir_header(&mut rsrc, 1);
    let grp_lang_off = off_lang_dirs + n * 24;
    push_dir_entry(&mut rsrc, 1, 0x8000_0000 | (grp_lang_off as u32));
    debug_assert_eq!(rsrc.len(), off_lang_dirs);

    // Level 3: Language directories (0x0409 en-US)
    for i in 0..=n {
        let data_entry_off = off_data_entries + i * 16;
        push_dir_header(&mut rsrc, 1);
        push_dir_entry(&mut rsrc, 0x0409, data_entry_off as u32);
    }
    debug_assert_eq!(rsrc.len(), off_data_entries);

    // Leaf IMAGE_RESOURCE_DATA_ENTRYs + collect relocations
    let mut relocs = Vec::with_capacity(n + 1);
    for (i, &(pay_off, pay_len)) in payload_offsets.iter().enumerate() {
        let entry_va = (off_data_entries + i * 16) as u32;
        relocs.push(entry_va);
        rsrc.extend_from_slice(&(pay_off as u32).to_le_bytes()); // relocated via IMAGE_REL_AMD64_ADDR32NB
        rsrc.extend_from_slice(&(pay_len as u32).to_le_bytes());
        rsrc.extend_from_slice(&0u32.to_le_bytes()); // CodePage
        rsrc.extend_from_slice(&0u32.to_le_bytes()); // Reserved
    }

    pad_to(&mut rsrc, off_payloads_start);
    for (i, f) in frames.iter().enumerate() {
        debug_assert_eq!(rsrc.len(), payload_offsets[i].0);
        rsrc.extend_from_slice(&f.data);
        let aligned = align4(rsrc.len());
        pad_to(&mut rsrc, aligned);
    }
    debug_assert_eq!(rsrc.len(), payload_offsets[n].0);
    rsrc.extend_from_slice(&grp);
    pad_to(&mut rsrc, total_rsrc_size);

    // Assemble x86_64 COFF object file
    let ptr_raw_data: u32 = 20 + 40;
    let ptr_relocs: u32 = ptr_raw_data + rsrc.len() as u32;
    let ptr_symtab: u32 = ptr_relocs + (relocs.len() as u32) * 10;

    let mut coff = Vec::with_capacity(ptr_symtab as usize + 18 + 4);

    // IMAGE_FILE_HEADER (20 bytes)
    coff.extend_from_slice(&0x8664u16.to_le_bytes()); // IMAGE_FILE_MACHINE_AMD64
    coff.extend_from_slice(&1u16.to_le_bytes());      // NumberOfSections
    coff.extend_from_slice(&0u32.to_le_bytes());      // TimeDateStamp
    coff.extend_from_slice(&ptr_symtab.to_le_bytes());
    coff.extend_from_slice(&1u32.to_le_bytes());      // NumberOfSymbols
    coff.extend_from_slice(&0u16.to_le_bytes());      // SizeOfOptionalHeader
    coff.extend_from_slice(&0u16.to_le_bytes());      // Characteristics

    // IMAGE_SECTION_HEADER (40 bytes)
    coff.extend_from_slice(b".rsrc\0\0\0");
    coff.extend_from_slice(&0u32.to_le_bytes());             // VirtualSize
    coff.extend_from_slice(&0u32.to_le_bytes());             // VirtualAddress
    coff.extend_from_slice(&(rsrc.len() as u32).to_le_bytes());
    coff.extend_from_slice(&ptr_raw_data.to_le_bytes());
    coff.extend_from_slice(&ptr_relocs.to_le_bytes());
    coff.extend_from_slice(&0u32.to_le_bytes());             // PointerToLinenumbers
    coff.extend_from_slice(&(relocs.len() as u16).to_le_bytes());
    coff.extend_from_slice(&0u16.to_le_bytes());             // NumberOfLinenumbers
    coff.extend_from_slice(&0x4000_0040u32.to_le_bytes());   // CNT_INITIALIZED_DATA | MEM_READ

    // Section raw data
    coff.extend_from_slice(&rsrc);

    // Relocations (IMAGE_REL_AMD64_ADDR32NB = 3)
    for va in relocs {
        coff.extend_from_slice(&va.to_le_bytes());
        coff.extend_from_slice(&0u32.to_le_bytes()); // SymbolTableIndex 0 (".rsrc")
        coff.extend_from_slice(&3u16.to_le_bytes()); // IMAGE_REL_AMD64_ADDR32NB
    }

    // Symbol Table: 1 section symbol for `.rsrc` (18 bytes)
    coff.extend_from_slice(b".rsrc\0\0\0");
    coff.extend_from_slice(&0u32.to_le_bytes()); // Value
    coff.extend_from_slice(&1i16.to_le_bytes()); // SectionNumber (1-based)
    coff.extend_from_slice(&0u16.to_le_bytes()); // Type
    coff.push(3);                                // StorageClass = IMAGE_SYM_CLASS_STATIC
    coff.push(0);                                // NumberOfAuxSymbols

    // Empty String Table (4 bytes)
    coff.extend_from_slice(&4u32.to_le_bytes());

    Ok(coff)
}

fn push_dir_header(buf: &mut Vec<u8>, num_id_entries: u16) {
    buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    buf.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    buf.extend_from_slice(&0u16.to_le_bytes()); // MajorVersion
    buf.extend_from_slice(&0u16.to_le_bytes()); // MinorVersion
    buf.extend_from_slice(&0u16.to_le_bytes()); // NumberOfNamedEntries
    buf.extend_from_slice(&num_id_entries.to_le_bytes());
}

fn push_dir_entry(buf: &mut Vec<u8>, id: u32, offset: u32) {
    buf.extend_from_slice(&id.to_le_bytes());
    buf.extend_from_slice(&offset.to_le_bytes());
}

fn align4(v: usize) -> usize {
    (v + 3) & !3
}

fn pad_to(buf: &mut Vec<u8>, target: usize) {
    while buf.len() < target {
        buf.push(0);
    }
}
