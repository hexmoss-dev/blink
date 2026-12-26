//! ISOBMFF/HEIF container brand detection and upright dimension parsing.

use std::{
    collections::HashMap,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use super::{MAX_ISOBMFF_BOXES, next_file_box, open_regular_file};

const MAX_HEIF_META_BYTES: usize = 4 * 1024 * 1024;
const AVIF_BRANDS: &[&[u8; 4]] = &[b"avif", b"avis"];
const HEIC_BRANDS: &[&[u8; 4]] = &[b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx"];
const HEIF_GENERIC_BRANDS: &[&[u8; 4]] = &[b"mif1", b"msf1"];

pub(super) fn heif_mime(bytes: &[u8]) -> Option<&'static str> {
    let (kind, body) = slice_first_box(bytes)?;
    if &kind != b"ftyp" {
        return None;
    }
    let mut generic_heif = false;
    let mut heic_brand = false;
    for (idx, brand) in body.as_chunks::<4>().0.iter().enumerate() {
        if idx == 1 {
            continue;
        }
        if AVIF_BRANDS.contains(&brand) {
            return Some("image/avif");
        }
        if HEIC_BRANDS.contains(&brand) {
            heic_brand = true;
        } else if HEIF_GENERIC_BRANDS.contains(&brand) {
            generic_heif = true;
        }
    }
    if heic_brand {
        Some("image/heic")
    } else if generic_heif {
        Some("image/heif")
    } else {
        None
    }
}

pub(super) fn heif_dimensions(path: &Path) -> Option<(u32, u32)> {
    let mut file = open_regular_file(path)?;
    for _ in 0..MAX_ISOBMFF_BOXES {
        let (kind, body_len, next_pos) = next_file_box(&mut file)?;
        if &kind == b"meta" {
            let limit = body_len.min(MAX_HEIF_META_BYTES as u64);
            let mut meta = Vec::new();
            file.take(limit).read_to_end(&mut meta).ok()?;
            return parse_heif_meta(&meta);
        }
        let Some(pos) = next_pos else {
            break;
        };
        file.seek(SeekFrom::Start(pos)).ok()?;
    }
    None
}

#[derive(Clone, Copy)]
enum HeifProp {
    Size(u32, u32),
    Turn(u8),
    Other,
}

pub(super) fn parse_heif_meta(meta: &[u8]) -> Option<(u32, u32)> {
    let children = meta.get(4..)?;
    let mut primary = None;
    let mut props = Vec::new();
    let mut assoc: HashMap<u32, Vec<usize>> = HashMap::new();
    for (kind, body) in slice_boxes(children) {
        match &kind {
            b"pitm" => primary = parse_pitm(body),
            b"iprp" => parse_iprp(body, &mut props, &mut assoc),
            _ => {}
        }
    }
    if let Some(id) = primary
        && let Some(indices) = assoc.get(&id)
    {
        let mut size = None;
        let mut turn = 0_u8;
        for &idx in indices {
            match props.get(idx).copied() {
                Some(HeifProp::Size(w, h)) => size = Some((w, h)),
                Some(HeifProp::Turn(angle)) => turn = angle,
                _ => {}
            }
        }
        if let Some((w, h)) = size.filter(|&(w, h)| w > 0 && h > 0) {
            return Some(if turn % 2 == 1 { (h, w) } else { (w, h) });
        }
    }
    props
        .into_iter()
        .filter_map(|prop| match prop {
            HeifProp::Size(w, h) if w > 0 && h > 0 => Some((w, h)),
            _ => None,
        })
        .max_by_key(|&(w, h)| u64::from(w) * u64::from(h))
}

fn parse_pitm(body: &[u8]) -> Option<u32> {
    let version = *body.first()?;
    if version == 0 {
        let bytes: [u8; 2] = body.get(4..6)?.try_into().ok()?;
        Some(u32::from(u16::from_be_bytes(bytes)))
    } else {
        let bytes: [u8; 4] = body.get(4..8)?.try_into().ok()?;
        Some(u32::from_be_bytes(bytes))
    }
}

fn parse_iprp(body: &[u8], props: &mut Vec<HeifProp>, assoc: &mut HashMap<u32, Vec<usize>>) {
    for (kind, child) in slice_boxes(body) {
        match &kind {
            b"ipco" => props.extend(
                slice_boxes(child)
                    .into_iter()
                    .map(|(prop_kind, prop_body)| parse_heif_prop(prop_kind, prop_body)),
            ),
            b"ipma" => parse_ipma(child, assoc),
            _ => {}
        }
    }
}

fn parse_heif_prop(kind: [u8; 4], body: &[u8]) -> HeifProp {
    match &kind {
        b"ispe" => {
            let Some(w_bytes) = body.get(4..8).and_then(|s| s.try_into().ok()) else {
                return HeifProp::Other;
            };
            let Some(h_bytes) = body.get(8..12).and_then(|s| s.try_into().ok()) else {
                return HeifProp::Other;
            };
            HeifProp::Size(u32::from_be_bytes(w_bytes), u32::from_be_bytes(h_bytes))
        }
        b"irot" => body
            .first()
            .map_or(HeifProp::Other, |&byte| HeifProp::Turn(byte & 3)),
        _ => HeifProp::Other,
    }
}

fn parse_ipma(body: &[u8], assoc: &mut HashMap<u32, Vec<usize>>) {
    let Some(header) = body.get(0..4).and_then(|s| s.try_into().ok()) else {
        return;
    };
    let word = u32::from_be_bytes(header);
    let version = (word >> 24) as u8;
    let flags = word & 0x00FF_FFFF;
    let Some(count_bytes) = body.get(4..8).and_then(|s| s.try_into().ok()) else {
        return;
    };
    let count = u32::from_be_bytes(count_bytes).min(4096);
    let mut at = 8_usize;
    for _ in 0..count {
        let Some(id) = read_item_id(body, &mut at, version) else {
            return;
        };
        let Some(&assoc_count) = body.get(at) else {
            return;
        };
        at += 1;
        let entry = assoc.entry(id).or_default();
        let wide = flags & 1 != 0;
        for _ in 0..assoc_count {
            let Some(index) = read_ipma_index(body, &mut at, wide) else {
                return;
            };
            if let Some(place) = index.checked_sub(1) {
                entry.push(place);
            }
        }
    }
}

fn read_ipma_index(body: &[u8], at: &mut usize, wide: bool) -> Option<usize> {
    if !wide {
        let byte = *body.get(*at)?;
        *at += 1;
        return Some(usize::from(byte & 0x7F));
    }
    let bytes: [u8; 2] = body.get(*at..*at + 2)?.try_into().ok()?;
    *at += 2;
    Some(usize::from(u16::from_be_bytes(bytes) & 0x7FFF))
}

fn read_item_id(body: &[u8], at: &mut usize, version: u8) -> Option<u32> {
    if version == 0 {
        let bytes: [u8; 2] = body.get(*at..*at + 2)?.try_into().ok()?;
        *at += 2;
        Some(u32::from(u16::from_be_bytes(bytes)))
    } else {
        let bytes: [u8; 4] = body.get(*at..*at + 4)?.try_into().ok()?;
        *at += 4;
        Some(u32::from_be_bytes(bytes))
    }
}

fn slice_first_box(data: &[u8]) -> Option<([u8; 4], &[u8])> {
    slice_boxes(data).into_iter().next()
}

fn slice_boxes(mut data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    while data.len() >= 8 && out.len() < 512 {
        let raw_size = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
        let kind = [data[4], data[5], data[6], data[7]];
        let Some((header, size)) = box_slice_bounds(raw_size, data) else {
            break;
        };
        if size < header || size > data.len() {
            break;
        }
        out.push((kind, &data[header..size]));
        data = &data[size..];
    }
    out
}

fn box_slice_bounds(raw_size: u32, data: &[u8]) -> Option<(usize, usize)> {
    match raw_size {
        0 => Some((8, data.len())),
        1 => {
            let ext: [u8; 8] = data.get(8..16)?.try_into().ok()?;
            Some((16, usize::try_from(u64::from_be_bytes(ext)).ok()?))
        }
        n => Some((8, n as usize)),
    }
}
