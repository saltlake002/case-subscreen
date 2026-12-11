//! Pure-Rust zero-dependency Windows x86_64 COFF `.rsrc` icon resource emitter.
//! Embeds `assets/monolith.ico` as RT_GROUP_ICON (#1) + RT_ICON (#1..N) directly into
//! `case-subscreen-agent.exe` without requiring external `windres.exe` or `rc.exe`.

use std::env;
use std::fs;
use std::path::PathBuf;

fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn align4(buf: &mut Vec<u8>) {
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

fn patch_u32(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn build_rsrc_coff(ico: &[u8]) -> Result<Vec<u8>, String> {
    if ico.len() < 6 {
        return Err("ICO file too small".into());
    }
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let ico_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    if reserved != 0 || ico_type != 1 || count == 0 {
        return Err("Invalid ICO header".into());
    }
    if ico.len() < 6 + count * 16 {
        return Err("Truncated ICO directory".into());
    }

    // Parse icon entries & construct RT_GROUP_ICON payload (GRPICONDIR)
    let mut group_data = Vec::with_capacity(6 + count * 14);
    push_u16(&mut group_data, 0);
    push_u16(&mut group_data, 1);
    push_u16(&mut group_data, count as u16);

    let mut images: Vec<&[u8]> = Vec::with_capacity(count);
    for i in 0..count {
        let e = &ico[6 + i * 16..6 + (i + 1) * 16];
        let size = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
        let offset = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
        if offset + size > ico.len() {
            return Err(format!("ICO entry {} out of bounds", i));
        }
        images.push(&ico[offset..offset + size]);

        // GRPICONDIRENTRY: first 12 bytes identical to ICONDIRENTRY + 2-byte resource ID
        group_data.extend_from_slice(&e[0..12]);
        push_u16(&mut group_data, (i + 1) as u16);
    }

    // Build `.rsrc` resource tree
    let mut rsrc = Vec::new();
    let mut reloc_vaddrs: Vec<u32> = Vec::with_capacity(count + 1);

    let push_dir_hdr = |buf: &mut Vec<u8>, id_entries: u16| {
        push_u32(buf, 0); // Characteristics
        push_u32(buf, 0); // TimeDateStamp
        push_u16(buf, 0); // MajorVersion
        push_u16(buf, 0); // MinorVersion
        push_u16(buf, 0); // NumberOfNamedEntries
        push_u16(buf, id_entries); // NumberOfIdEntries
    };

    // Level 1: Root directory (2 types: RT_ICON = 3, RT_GROUP_ICON = 14)
    push_dir_hdr(&mut rsrc, 2);
    push_u32(&mut rsrc, 3); // RT_ICON
    let root_icon_off_pos = rsrc.len();
    push_u32(&mut rsrc, 0);
    push_u32(&mut rsrc, 14); // RT_GROUP_ICON
    let root_group_off_pos = rsrc.len();
    push_u32(&mut rsrc, 0);

    // Level 2A: RT_ICON IDs (1..=count)
    let lvl2_icon_off = rsrc.len() as u32;
    patch_u32(&mut rsrc, root_icon_off_pos, 0x8000_0000 | lvl2_icon_off);
    push_dir_hdr(&mut rsrc, count as u16);
    let mut icon_lang_off_positions = Vec::with_capacity(count);
    for i in 0..count {
        push_u32(&mut rsrc, (i + 1) as u32);
        icon_lang_off_positions.push(rsrc.len());
        push_u32(&mut rsrc, 0);
    }

    // Level 2B: RT_GROUP_ICON ID (1)
    let lvl2_group_off = rsrc.len() as u32;
    patch_u32(&mut rsrc, root_group_off_pos, 0x8000_0000 | lvl2_group_off);
    push_dir_hdr(&mut rsrc, 1);
    push_u32(&mut rsrc, 1);
    let group_lang_off_pos = rsrc.len();
    push_u32(&mut rsrc, 0);

    // Level 3: Language directories (en-US = 0x0409)
    let mut icon_data_entry_off_positions = Vec::with_capacity(count);
    for pos in icon_lang_off_positions {
        let lang_off = rsrc.len() as u32;
        patch_u32(&mut rsrc, pos, 0x8000_0000 | lang_off);
        push_dir_hdr(&mut rsrc, 1);
        push_u32(&mut rsrc, 0x0409);
        icon_data_entry_off_positions.push(rsrc.len());
        push_u32(&mut rsrc, 0);
    }
    let group_lang_off = rsrc.len() as u32;
    patch_u32(&mut rsrc, group_lang_off_pos, 0x8000_0000 | group_lang_off);
    push_dir_hdr(&mut rsrc, 1);
    push_u32(&mut rsrc, 0x0409);
    let group_data_entry_off_pos = rsrc.len();
    push_u32(&mut rsrc, 0);

    // Leaf IMAGE_RESOURCE_DATA_ENTRY records (16 bytes each)
    let mut icon_rva_positions = Vec::with_capacity(count);
    for (i, pos) in icon_data_entry_off_positions.into_iter().enumerate() {
        let entry_off = rsrc.len() as u32;
        patch_u32(&mut rsrc, pos, entry_off);
        reloc_vaddrs.push(entry_off);
        icon_rva_positions.push(rsrc.len());
        push_u32(&mut rsrc, 0); // OffsetToData (patched + ADDR32NB relocated)
        push_u32(&mut rsrc, images[i].len() as u32);
        push_u32(&mut rsrc, 0);
        push_u32(&mut rsrc, 0);
    }
    let group_entry_off = rsrc.len() as u32;
    patch_u32(&mut rsrc, group_data_entry_off_pos, group_entry_off);
    reloc_vaddrs.push(group_entry_off);
    let group_rva_pos = rsrc.len();
    push_u32(&mut rsrc, 0);
    push_u32(&mut rsrc, group_data.len() as u32);
    push_u32(&mut rsrc, 0);
    push_u32(&mut rsrc, 0);

    // Payloads (4-byte aligned)
    for (i, img) in images.iter().enumerate() {
        align4(&mut rsrc);
        let data_off = rsrc.len() as u32;
        patch_u32(&mut rsrc, icon_rva_positions[i], data_off);
        rsrc.extend_from_slice(img);
    }
    align4(&mut rsrc);
    let group_off = rsrc.len() as u32;
    patch_u32(&mut rsrc, group_rva_pos, group_off);
    rsrc.extend_from_slice(&group_data);
    align4(&mut rsrc);

    // Wrap `.rsrc` into a standard x86_64 COFF object file
    const RAW_DATA_OFF: u32 = 20 + 40;
    let reloc_off = RAW_DATA_OFF + rsrc.len() as u32;
    let reloc_count = reloc_vaddrs.len() as u16;
    let symtab_off = reloc_off + (reloc_vaddrs.len() as u32) * 10;

    let mut obj = Vec::with_capacity(symtab_off as usize + 18 + 4);

    // IMAGE_FILE_HEADER (20 bytes)
    push_u16(&mut obj, 0x8664); // IMAGE_FILE_MACHINE_AMD64
    push_u16(&mut obj, 1); // NumberOfSections
    push_u32(&mut obj, 0); // TimeDateStamp
    push_u32(&mut obj, symtab_off);
    push_u32(&mut obj, 1); // NumberOfSymbols
    push_u16(&mut obj, 0); // SizeOfOptionalHeader
    push_u16(&mut obj, 0); // Characteristics

    // IMAGE_SECTION_HEADER (40 bytes)
    obj.extend_from_slice(b".rsrc\0\0\0");
    push_u32(&mut obj, 0); // VirtualSize
    push_u32(&mut obj, 0); // VirtualAddress
    push_u32(&mut obj, rsrc.len() as u32); // SizeOfRawData
    push_u32(&mut obj, RAW_DATA_OFF); // PointerToRawData
    push_u32(&mut obj, reloc_off); // PointerToRelocations
    push_u32(&mut obj, 0); // PointerToLinenumbers
    push_u16(&mut obj, reloc_count); // NumberOfRelocations
    push_u16(&mut obj, 0); // NumberOfLinenumbers
    push_u32(&mut obj, 0x4000_0040); // CNT_INITIALIZED_DATA | MEM_READ

    // Section raw data
    obj.extend_from_slice(&rsrc);

    // Relocations: IMAGE_REL_AMD64_ADDR32NB (0x0003) referencing symbol 0 (.rsrc)
    for vaddr in reloc_vaddrs {
        push_u32(&mut obj, vaddr);
        push_u32(&mut obj, 0);
        push_u16(&mut obj, 0x0003);
    }

    // Symbol table: 1 section symbol for `.rsrc` (18 bytes)
    obj.extend_from_slice(b".rsrc\0\0\0");
    push_u32(&mut obj, 0); // Value
    push_u16(&mut obj, 1); // SectionNumber (1-based)
    push_u16(&mut obj, 0); // Type
    obj.push(3); // IMAGE_SYM_CLASS_STATIC
    obj.push(0); // NumberOfAuxSymbols

    // Empty COFF string table (4 bytes: total size = 4)
    push_u32(&mut obj, 4);

    Ok(obj)
}

fn main() {
    println!("cargo:rerun-if-changed=assets/monolith.ico");
    println!("cargo:rerun-if-changed=build.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    assert_eq!(env::var("CARGO_CFG_TARGET_ARCH").as_deref(),Ok("x86_64"),"Windows x64 is required for the embedded COFF resource and PawnIO");
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir.join("assets").join("monolith.ico");
    let Ok(ico_bytes) = fs::read(&ico_path) else {
        panic!("missing assets/monolith.ico");
    };

    match build_rsrc_coff(&ico_bytes) {
        Ok(obj_bytes) => {
            let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
            let obj_path = out_dir.join("monolith_icon_rsrc.o");
            fs::write(&obj_path, obj_bytes).expect("failed to write COFF icon resource");
            println!("cargo:rustc-link-arg={}", obj_path.display());
        }
        Err(err) => {
            panic!("invalid icon resource: {}",err);
        }
    }
}
