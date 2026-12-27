//! Local image header inspection, MIME detection, and sandboxed PDF decoding.
//!
//! Covers standard rasters regardless of file extension, SVG/SVGZ, AVIF/HEIC/HEIF,
//! and JPEG XL without adding crates beyond Blink's existing dependency tree.

mod heif;

use std::{
    fs::{self, File},
    io::{BufReader, Read, Seek, SeekFrom},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use image::{DynamicImage, ImageDecoder, ImageReader, imageops::FilterType, metadata::Orientation};

#[cfg(test)]
use heif::parse_heif_meta;
use heif::{heif_dimensions, heif_mime};

const MAX_SVG_HEADER_BYTES: usize = 64 * 1024;
pub(super) const MAX_ISOBMFF_BOXES: usize = 64;
const MAX_SVG_DIMENSION: u32 = 16_384;
const LOADER_HEADER_BYTES: usize = 12;
const LOADER_NAME: &str = "meridian-picture-loader";
const FLATPAK_LIBEXECDIR: &str = "/app/libexec";
const COMPILED_LIBEXECDIR: Option<&str> = option_env!("LIBEXECDIR");
const FALLBACK_LIBEXECDIRS: &[&str] = &["/usr/libexec", "/usr/lib", "/usr/lib/meridian"];
#[cfg(target_os = "linux")]
const O_NONBLOCK: i32 = 0o4000;

const JXL_CONTAINER_SIG: &[u8; 12] = b"\0\0\0\x0cJXL \r\n\x87\n";

/// Decoded straight-RGBA image buffer ready for Cairo PDF painting.
pub struct DecodedRgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Upright `(width, height)` in pixels for any supported local image file,
/// determined from file contents rather than filename extension.
pub fn dimensions(path: &Path) -> Option<(u32, u32)> {
    if let Some(dims) = raster_dimensions(path) {
        return Some(dims);
    }
    let head = read_head(path, MAX_SVG_HEADER_BYTES)?;
    if is_jxl(&head) {
        return jxl_dimensions(path, &head);
    }
    if heif_mime(&head).is_some() {
        return heif_dimensions(path);
    }
    if let Some(dims) = svg_dimensions(&head) {
        return Some(dims);
    }
    if is_svgz(path, &head) {
        return Some((300, 150));
    }
    None
}

/// Recognizes the MIME type of an in-memory image buffer for HTML export.
pub fn mime_type(bytes: &[u8]) -> Option<&'static str> {
    if let Ok(format) = image::guess_format(bytes) {
        return Some(format.to_mime_type());
    }
    if let Some(mime) = heif_mime(bytes) {
        return Some(mime);
    }
    if is_jxl(bytes) {
        return Some("image/jxl");
    }
    // Raw gzipped SVGZ cannot be embedded as data:image/svg+xml without decompression.
    if is_svg(bytes) {
        return Some("image/svg+xml");
    }
    None
}

/// Whether `path` holds an SVG or gzipped SVG drawing.
pub fn is_svg_file(path: &Path) -> bool {
    let Some(head) = read_head(path, MAX_SVG_HEADER_BYTES) else {
        return false;
    };
    is_svg(&head) || is_svgz(path, &head)
}

/// Decodes a local image into straight RGBA for PDF export, scaling down to
/// `target_longest` pixels on its longest side (or rasterizing SVGs at that size).
pub fn decode_for_pdf(
    path: &Path,
    target_longest: u32,
    max_pixels: u64,
    loader_override: Option<&Path>,
) -> Option<DecodedRgba> {
    if target_longest == 0 {
        return None;
    }
    if let Some(decoded) = decode_raster_for_pdf(path, target_longest, max_pixels) {
        return Some(decoded);
    }
    let program = match loader_override {
        Some(override_path) => {
            is_executable_file(override_path).then(|| override_path.to_path_buf())?
        }
        None => find_picture_loader()?,
    };
    decode_via_loader_program(
        &program,
        path,
        target_longest,
        max_pixels,
        is_svg_file(path),
    )
}

#[cfg(test)]
pub(crate) fn has_picture_loader() -> bool {
    find_picture_loader().is_some()
}

pub(super) fn open_regular_file(path: &Path) -> Option<File> {
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "linux")]
    opts.custom_flags(O_NONBLOCK);
    let file = opts.open(path).ok()?;
    file.metadata().ok()?.is_file().then_some(file)
}

fn read_head(path: &Path, limit: usize) -> Option<Vec<u8>> {
    let file = open_regular_file(path)?;
    let mut buf = Vec::new();
    file.take(limit as u64).read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn orientation_swaps_axes(orientation: Orientation) -> bool {
    matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    )
}

fn raster_dimensions(path: &Path) -> Option<(u32, u32)> {
    let file = open_regular_file(path)?;
    let reader = ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let (w, h) = if orientation_swaps_axes(orientation) {
        (h, w)
    } else {
        (w, h)
    };
    (w > 0 && h > 0).then_some((w, h))
}

fn decode_raster_for_pdf(path: &Path, target_longest: u32, max_pixels: u64) -> Option<DecodedRgba> {
    let file = open_regular_file(path)?;
    let reader = ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    let (raw_w, raw_h) = decoder.dimensions();
    if raw_w == 0 || raw_h == 0 || u64::from(raw_w).saturating_mul(u64::from(raw_h)) > max_pixels {
        return None;
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut raster = DynamicImage::from_decoder(decoder).ok()?;
    raster.apply_orientation(orientation);
    let (w, h) = (raster.width(), raster.height());
    let longest = w.max(h);
    let resized = if longest > target_longest {
        let scale = f64::from(target_longest) / f64::from(longest);
        let new_w = ((f64::from(w) * scale).round() as u32).max(1);
        let new_h = ((f64::from(h) * scale).round() as u32).max(1);
        raster.resize(new_w, new_h, FilterType::Triangle)
    } else {
        raster
    };
    let rgba = resized.into_rgba8();
    Some(DecodedRgba {
        width: rgba.width(),
        height: rgba.height(),
        pixels: rgba.into_raw(),
    })
}

fn is_svgz(path: &Path, head: &[u8]) -> bool {
    head.starts_with(&[0x1F, 0x8B])
        && path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("svgz"))
}

fn is_svg(bytes: &[u8]) -> bool {
    find_svg_open_tag(bytes).is_some()
}

fn svg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let tag = find_svg_open_tag(bytes)?;
    let mut width = None;
    let mut height = None;
    let mut viewbox = None;
    for (name, value) in parse_tag_attributes(tag) {
        if name.eq_ignore_ascii_case("width") {
            width = parse_svg_length(value);
        } else if name.eq_ignore_ascii_case("height") {
            height = parse_svg_length(value);
        } else if name.eq_ignore_ascii_case("viewBox") {
            viewbox = parse_svg_viewbox(value);
        }
    }
    let (w, h) = match (width, height, viewbox) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some((vb_w, vb_h))) => (w, w * vb_h / vb_w),
        (None, Some(h), Some((vb_w, vb_h))) => (h * vb_w / vb_h, h),
        (None, None, Some((vb_w, vb_h))) => (vb_w, vb_h),
        (Some(w), None, None) => (w, 150.0),
        (None, Some(h), None) => (300.0, h),
        (None, None, None) => (300.0, 150.0),
    };
    let clamped = |val: f64| (val.round() as u32).clamp(1, MAX_SVG_DIMENSION);
    Some((clamped(w), clamped(h)))
}

/// Locates the root `<svg ...>` opening tag after skipping UTF-8 BOM, XML
/// declarations, comments, and DOCTYPE prologs, returning its attribute slice.
fn find_svg_open_tag(bytes: &[u8]) -> Option<&str> {
    let head = &bytes[..bytes.len().min(MAX_SVG_HEADER_BYTES)];
    let text = std::str::from_utf8(head).ok().or_else(|| {
        let valid_up_to = std::str::from_utf8(head).err()?.valid_up_to();
        std::str::from_utf8(&head[..valid_up_to]).ok()
    })?;
    let mut rest = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("<!--") {
            let end = after.find("-->")?;
            rest = &after[end + 3..];
        } else if let Some(after) = rest.strip_prefix("<?") {
            let end = after.find("?>")?;
            rest = &after[end + 2..];
        } else if rest.len() >= 2 && rest.starts_with("<!") {
            rest = skip_doctype_or_decl(rest)?;
        } else {
            break;
        }
    }
    let after_lt = rest.strip_prefix('<')?;
    if after_lt.len() < 3 || !after_lt[..3].eq_ignore_ascii_case("svg") {
        return None;
    }
    let after_name = &after_lt[3..];
    let next = after_name.as_bytes().first().copied()?;
    if !next.is_ascii_whitespace() && next != b'>' && next != b'/' {
        return None;
    }
    let end = find_tag_close(after_name)?;
    Some(&after_name[..end])
}

fn skip_doctype_or_decl(text: &str) -> Option<&str> {
    let bytes = text.as_bytes();
    let mut depth = 0_usize;
    let mut quote = None;
    for (idx, &byte) in bytes.iter().enumerate().skip(2) {
        if let Some(q) = quote {
            if byte == q {
                quote = None;
            }
            continue;
        }
        match byte {
            b'"' | b'\'' => quote = Some(byte),
            b'[' => depth += 1,
            b']' => depth = depth.saturating_sub(1),
            b'>' if depth == 0 => return Some(&text[idx + 1..]),
            _ => {}
        }
    }
    None
}

fn find_tag_close(attrs: &str) -> Option<usize> {
    let mut quote = None;
    for (idx, byte) in attrs.bytes().enumerate() {
        if let Some(q) = quote {
            if byte == q {
                quote = None;
            }
            continue;
        }
        match byte {
            b'"' | b'\'' => quote = Some(byte),
            b'>' => return Some(idx),
            _ => {}
        }
    }
    None
}

fn parse_tag_attributes(mut attrs: &str) -> Vec<(&str, &str)> {
    let mut found = Vec::new();
    loop {
        attrs = attrs.trim_start();
        if attrs.is_empty() || attrs.starts_with('/') {
            break;
        }
        let name_end = attrs
            .find(|c: char| c.is_ascii_whitespace() || c == '=' || c == '/')
            .unwrap_or(attrs.len());
        let name = &attrs[..name_end];
        attrs = attrs[name_end..].trim_start();
        let Some(after_eq) = attrs.strip_prefix('=') else {
            continue;
        };
        attrs = after_eq.trim_start();
        let Some(quote) = attrs.as_bytes().first().copied() else {
            break;
        };
        if quote != b'"' && quote != b'\'' {
            let end = attrs
                .find(|c: char| c.is_ascii_whitespace() || c == '/')
                .unwrap_or(attrs.len());
            found.push((name, &attrs[..end]));
            attrs = &attrs[end..];
            continue;
        }
        let inner = &attrs[1..];
        let Some(end) = inner.find(char::from(quote)) else {
            break;
        };
        found.push((name, &inner[..end]));
        attrs = &inner[end + 1..];
    }
    found
}

fn parse_svg_length(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    let unit_at = trimmed
        .find(|c: char| !matches!(c, '0'..='9' | '.' | '+' | '-' | 'e' | 'E'))
        .unwrap_or(trimmed.len());
    let value: f64 = trimmed[..unit_at].parse().ok()?;
    if !value.is_finite() || value <= 0.0 {
        return None;
    }
    let unit = trimmed[unit_at..].trim();
    let px = match unit.to_ascii_lowercase().as_str() {
        "" | "px" => value,
        "pt" => value * (96.0 / 72.0),
        "pc" => value * 16.0,
        "in" => value * 96.0,
        "cm" => value * (96.0 / 2.54),
        "mm" => value * (96.0 / 25.4),
        "q" => value * (96.0 / 101.6),
        _ => return None,
    };
    (px.is_finite() && px > 0.0).then_some(px)
}

fn parse_svg_viewbox(raw: &str) -> Option<(f64, f64)> {
    let nums: Vec<f64> = raw
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|part| !part.is_empty())
        .map(str::parse)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let [_, _, w, h] = nums.as_slice() else {
        return None;
    };
    (w.is_finite() && h.is_finite() && *w > 0.0 && *h > 0.0).then_some((*w, *h))
}

fn is_jxl(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0x0A]) || bytes.starts_with(JXL_CONTAINER_SIG)
}

fn jxl_dimensions(path: &Path, head: &[u8]) -> Option<(u32, u32)> {
    let mut header = [0_u8; 16];
    let len = if head.starts_with(&[0xFF, 0x0A]) {
        let take = head.len().min(header.len());
        header[..take].copy_from_slice(&head[..take]);
        take
    } else {
        read_jxl_container_header(path, &mut header)?
    };
    parse_jxl_size_header(&header, len)
}

fn read_jxl_container_header(path: &Path, out: &mut [u8; 16]) -> Option<usize> {
    let mut file = open_regular_file(path)?;
    file.seek(SeekFrom::Start(12)).ok()?;
    let mut filled = 0_usize;
    for _ in 0..MAX_ISOBMFF_BOXES {
        let (kind, body_len, next_pos) = next_file_box(&mut file)?;
        if &kind == b"jxlc" {
            let want = body_len.min(out.len() as u64);
            filled = read_up_to(&mut file, out, want as usize)?;
            break;
        }
        if &kind == b"jxlp" {
            if body_len < 4 {
                return None;
            }
            let mut idx = [0_u8; 4];
            file.read_exact(&mut idx).ok()?;
            let remain = (body_len - 4).min((out.len() - filled) as u64) as usize;
            filled += read_up_to(&mut file, &mut out[filled..], remain)?;
            if filled == out.len() || (idx[0] & 0x80) != 0 {
                break;
            }
        }
        let Some(pos) = next_pos else {
            break;
        };
        file.seek(SeekFrom::Start(pos)).ok()?;
    }
    Some(filled)
}

fn parse_jxl_size_header(header: &[u8; 16], bytes_read: usize) -> Option<(u32, u32)> {
    if bytes_read < 2 || &header[..2] != b"\xFF\x0A" {
        return None;
    }
    let bits = u128::from_le_bytes(*header);
    let total_bits = bytes_read * 8;
    let is_small = read_le_bits(bits, 16, 1, total_bits)? != 0;
    let (h_bits, h_off, h_shift) = if is_small {
        (5, 17, 3)
    } else {
        let sel = read_le_bits(bits, 17, 2, total_bits)?;
        (jxl_dim_bits(sel)?, 19, 0)
    };
    let height = (read_le_bits(bits, h_off, h_bits, total_bits)? + 1) << h_shift;
    let ratio_off = h_off + h_bits;
    let ratio = read_le_bits(bits, ratio_off, 3, total_bits)?;
    let (width, meta_off) = if ratio == 0 {
        let (w_bits, w_off, w_shift) = if is_small {
            (5, ratio_off + 3, 3)
        } else {
            let sel = read_le_bits(bits, ratio_off + 3, 2, total_bits)?;
            (jxl_dim_bits(sel)?, ratio_off + 5, 0)
        };
        let width = (read_le_bits(bits, w_off, w_bits, total_bits)? + 1) << w_shift;
        (width, w_off + w_bits)
    } else {
        (jxl_ratio_width(height, ratio)?, ratio_off + 3)
    };
    let orientation = jxl_orientation(bits, meta_off, total_bits).unwrap_or(0);
    let (w, h) = if orientation < 4 {
        (width, height)
    } else {
        (height, width)
    };
    let w = u32::try_from(w).ok()?;
    let h = u32::try_from(h).ok()?;
    (w > 0 && h > 0).then_some((w, h))
}

fn jxl_dim_bits(selector: u64) -> Option<usize> {
    match selector {
        0 => Some(9),
        1 => Some(13),
        2 => Some(18),
        3 => Some(30),
        _ => None,
    }
}

fn jxl_ratio_width(height: u64, ratio: u64) -> Option<u64> {
    let scaled = |num: u64, den: u64| height.checked_mul(num).map(|v| v / den);
    match ratio {
        1 => Some(height),
        2 => scaled(12, 10),
        3 => scaled(4, 3),
        4 => scaled(3, 2),
        5 => scaled(16, 9),
        6 => scaled(5, 4),
        7 => height.checked_mul(2),
        _ => None,
    }
}

fn jxl_orientation(bits: u128, offset: usize, total_bits: usize) -> Option<u64> {
    let all_default = read_le_bits(bits, offset, 1, total_bits)? != 0;
    if all_default {
        return Some(0);
    }
    let extra = read_le_bits(bits, offset + 1, 1, total_bits)? != 0;
    if !extra {
        return Some(0);
    }
    read_le_bits(bits, offset + 2, 3, total_bits)
}

fn read_le_bits(bits: u128, offset: usize, count: usize, total_bits: usize) -> Option<u64> {
    if count == 0 || count > 64 || offset.checked_add(count)? > total_bits {
        return None;
    }
    let mask = if count == 64 {
        u128::from(u64::MAX)
    } else {
        (1_u128 << count) - 1
    };
    u64::try_from((bits >> offset) & mask).ok()
}

pub(super) fn next_file_box(file: &mut File) -> Option<([u8; 4], u64, Option<u64>)> {
    let start = file.stream_position().ok()?;
    let mut head = [0_u8; 8];
    file.read_exact(&mut head).ok()?;
    let raw_size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
    let kind = [head[4], head[5], head[6], head[7]];
    let (header, size) = match raw_size {
        0 => {
            let total = file.metadata().ok()?.len();
            (8_u64, total.checked_sub(start)?)
        }
        1 => {
            let mut ext = [0_u8; 8];
            file.read_exact(&mut ext).ok()?;
            (16_u64, u64::from_be_bytes(ext))
        }
        n => (8_u64, u64::from(n)),
    };
    let body_len = size.checked_sub(header)?;
    let next_pos = if raw_size == 0 {
        None
    } else {
        start.checked_add(size)
    };
    Some((kind, body_len, next_pos))
}

fn read_up_to(file: &mut File, buf: &mut [u8], want: usize) -> Option<usize> {
    let target = want.min(buf.len());
    let mut total = 0;
    while total < target {
        let got = file.read(&mut buf[total..target]).ok()?;
        if got == 0 {
            break;
        }
        total += got;
    }
    Some(total)
}

fn decode_via_loader_program(
    program: &Path,
    path: &Path,
    target_longest: u32,
    max_pixels: u64,
    is_drawing: bool,
) -> Option<DecodedRgba> {
    let file = open_regular_file(path)?;
    let capped = target_longest.clamp(1, MAX_SVG_DIMENSION);
    let mut cmd = Command::new(program);
    if is_drawing {
        cmd.args(["--drawn", &capped.to_string()]);
    }
    cmd.args(["--largest", &capped.to_string()]);
    let mut child = cmd
        .stdin(Stdio::from(file))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let max_bytes = max_pixels
        .checked_mul(4)?
        .checked_add(LOADER_HEADER_BYTES as u64)?;
    let mut out = Vec::new();
    let read_ok = child
        .stdout
        .take()?
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut out)
        .is_ok();
    if !read_ok || out.len() as u64 > max_bytes {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    let status = child.wait().ok()?;
    if !status.success() {
        return None;
    }
    parse_loader_output(out, max_pixels)
}

fn parse_loader_output(mut out: Vec<u8>, max_pixels: u64) -> Option<DecodedRgba> {
    if out.len() < LOADER_HEADER_BYTES {
        return None;
    }
    let width = u32::from_le_bytes(out[0..4].try_into().ok()?);
    let height = u32::from_le_bytes(out[4..8].try_into().ok()?);
    let pixel_count = u64::from(width).checked_mul(u64::from(height))?;
    if width == 0 || height == 0 || pixel_count > max_pixels {
        return None;
    }
    let expected = usize::try_from(pixel_count.checked_mul(4)?).ok()?;
    let pixels = out.split_off(LOADER_HEADER_BYTES);
    if pixels.len() != expected {
        return None;
    }
    Some(DecodedRgba {
        width,
        height,
        pixels,
    })
}

fn find_picture_loader() -> Option<PathBuf> {
    if let Some(override_path) = std::env::var_os("MERIDIAN_PICTURE_LOADER")
        && !override_path.is_empty()
    {
        let candidate = PathBuf::from(override_path);
        return is_executable_file(&candidate).then_some(candidate);
    }
    let mut libexec_dirs: Vec<&Path> = Vec::with_capacity(FALLBACK_LIBEXECDIRS.len() + 2);
    if Path::new("/.flatpak-info").exists() {
        libexec_dirs.push(Path::new(FLATPAK_LIBEXECDIR));
    }
    if let Some(compiled) = COMPILED_LIBEXECDIR
        && !compiled.is_empty()
    {
        libexec_dirs.push(Path::new(compiled));
    }
    for dir in FALLBACK_LIBEXECDIRS {
        let path = Path::new(dir);
        if !libexec_dirs.contains(&path) {
            libexec_dirs.push(path);
        }
    }
    let exe_path = std::env::current_exe().ok();
    let exe_dir = exe_path.as_deref().and_then(Path::parent);
    let euid = fs::metadata("/proc/self").ok().map(|meta| meta.uid());
    let path_env = std::env::var_os("PATH");
    find_picture_loader_in(&libexec_dirs, exe_dir, path_env.as_deref(), euid)
}

fn find_picture_loader_in(
    libexec_dirs: &[&Path],
    exe_dir: Option<&Path>,
    path_env: Option<&std::ffi::OsStr>,
    euid: Option<u32>,
) -> Option<PathBuf> {
    for dir in libexec_dirs {
        let candidate = dir.join(LOADER_NAME);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    if let Some(dir) = exe_dir {
        let candidate = dir.join(LOADER_NAME);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    let euid = euid?;
    let path_env = path_env?;
    std::env::split_paths(path_env)
        .filter(|dir| dir.is_absolute() && is_trusted_dir(dir, euid))
        .map(|dir| dir.join(LOADER_NAME))
        .find(|candidate| is_executable_file(candidate))
}

fn is_executable_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|meta| meta.is_file() && (meta.mode() & 0o111) != 0)
}

fn is_trusted_dir(dir: &Path, euid: u32) -> bool {
    fs::metadata(dir).is_ok_and(|meta| {
        if !meta.is_dir() {
            return false;
        }
        let mode = meta.mode();
        if meta.uid() == 0 {
            (mode & 0o022) == 0
        } else {
            meta.uid() == euid && (mode & 0o002) == 0
        }
    })
}

#[cfg(test)]
mod tests;
