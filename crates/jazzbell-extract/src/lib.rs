//! Clean-room parser for extracting original graphics, cursors, icons, and audio
//! from a user-supplied 16-bit Windows 3.x New Executable (`NE`, e.g. `JEZZBALL.EXE`
//! or `WEP4UTIL.DLL`), 32-bit `PE` executable, or standalone `.WAV` asset.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryFormat {
    Win16Ne,
    Win32Pe,
    RiffWave,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    Cursor,
    Bitmap,
    Icon,
    Menu,
    Dialog,
    StringTable,
    GroupCursor,
    GroupIcon,
    Version,
    WaveAudio,
    Custom(u16),
}

impl ResourceKind {
    pub fn from_ne_type_id(raw: u16) -> Self {
        if (raw & 0x8000) != 0 {
            match raw & 0x7FFF {
                1 => Self::Cursor,
                2 => Self::Bitmap,
                3 => Self::Icon,
                4 => Self::Menu,
                5 => Self::Dialog,
                6 => Self::StringTable,
                12 => Self::GroupCursor,
                14 => Self::GroupIcon,
                16 => Self::Version,
                other => Self::Custom(other),
            }
        } else {
            Self::Custom(raw)
        }
    }
}

#[derive(Debug, Clone)]
pub struct DecodedBitmap {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub bits_per_pixel: u16,
    /// Top-down RGBA8 pixels (`width * height * 4` bytes).
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct ExtractedWave {
    pub id: String,
    /// Complete RIFF `WAVE` container bytes suitable for WebAudio `decodeAudioData`.
    pub wav_bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct RawResource {
    pub kind: ResourceKind,
    pub type_name: Option<String>,
    pub id: String,
    pub offset: usize,
    pub length: usize,
}

#[derive(Debug, Clone)]
pub struct ExtractedBundle {
    pub format: BinaryFormat,
    pub resources: Vec<RawResource>,
    pub bitmaps: Vec<DecodedBitmap>,
    pub waves: Vec<ExtractedWave>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractError {
    TooSmall,
    UnrecognizedHeader,
    TruncatedHeader(&'static str),
    InvalidDib(&'static str),
}

impl fmt::Display for ExtractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooSmall => write!(f, "file is too small to be a valid executable or WAV"),
            Self::UnrecognizedHeader => {
                write!(
                    f,
                    "unrecognized header (expected Win16 NE, Win32 PE, or RIFF WAVE)"
                )
            }
            Self::TruncatedHeader(ctx) => write!(f, "truncated binary structure: {ctx}"),
            Self::InvalidDib(ctx) => write!(f, "invalid Windows DIB bitmap: {ctx}"),
        }
    }
}

impl std::error::Error for ExtractError {}

fn read_u16_le(data: &[u8], off: usize) -> Result<u16, ExtractError> {
    let bytes = data
        .get(off..off + 2)
        .ok_or(ExtractError::TruncatedHeader("u16 out of bounds"))?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32_le(data: &[u8], off: usize) -> Result<u32, ExtractError> {
    let bytes = data
        .get(off..off + 4)
        .ok_or(ExtractError::TruncatedHeader("u32 out of bounds"))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_i32_le(data: &[u8], off: usize) -> Result<i32, ExtractError> {
    Ok(read_u32_le(data, off)? as i32)
}

/// Inspects and extracts resources from `JEZZBALL.EXE`, `WEP4UTIL.DLL`, or `.WAV` bytes.
pub fn extract_from_bytes(data: &[u8]) -> Result<ExtractedBundle, ExtractError> {
    if data.len() < 16 {
        return Err(ExtractError::TooSmall);
    }

    // Standalone RIFF WAVE file
    if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WAVE") {
        return Ok(ExtractedBundle {
            format: BinaryFormat::RiffWave,
            resources: vec![RawResource {
                kind: ResourceKind::WaveAudio,
                type_name: Some("WAVE".to_string()),
                id: "standalone.wav".to_string(),
                offset: 0,
                length: data.len(),
            }],
            bitmaps: Vec::new(),
            waves: vec![ExtractedWave {
                id: "standalone.wav".to_string(),
                wav_bytes: data.to_vec(),
            }],
        });
    }

    if !data.starts_with(b"MZ") {
        return Err(ExtractError::UnrecognizedHeader);
    }
    if data.len() < 0x40 {
        return Err(ExtractError::TruncatedHeader("MZ header"));
    }

    let ext_header_off = read_u32_le(data, 0x3C)? as usize;
    let sig = data
        .get(ext_header_off..ext_header_off + 2)
        .ok_or(ExtractError::TruncatedHeader("extended header offset"))?;

    if sig == b"NE" {
        parse_win16_ne(data, ext_header_off)
    } else if data.get(ext_header_off..ext_header_off + 4) == Some(b"PE\0\0") {
        parse_win32_pe_waves(data)
    } else {
        Err(ExtractError::UnrecognizedHeader)
    }
}

fn read_ne_pascal_string(data: &[u8], rsrc_table_abs: usize, rel_off: u16) -> Option<String> {
    let pos = rsrc_table_abs.checked_add(rel_off as usize)?;
    let len = *data.get(pos)? as usize;
    let slice = data.get(pos + 1..pos + 1 + len)?;
    Some(String::from_utf8_lossy(slice).into_owned())
}

fn parse_win16_ne(data: &[u8], ne_off: usize) -> Result<ExtractedBundle, ExtractError> {
    if ne_off + 0x40 > data.len() {
        return Err(ExtractError::TruncatedHeader("NE header"));
    }

    let rsrc_rel = read_u16_le(data, ne_off + 0x24)? as usize;
    let resident_rel = read_u16_le(data, ne_off + 0x26)? as usize;
    if rsrc_rel == resident_rel {
        // Valid NE binary with an empty resource table
        return Ok(ExtractedBundle {
            format: BinaryFormat::Win16Ne,
            resources: Vec::new(),
            bitmaps: Vec::new(),
            waves: Vec::new(),
        });
    }

    let rsrc_abs = ne_off + rsrc_rel;
    let align_shift = read_u16_le(data, rsrc_abs)? as u32;
    if align_shift > 16 {
        return Err(ExtractError::TruncatedHeader("invalid NE align shift"));
    }

    let mut cursor = rsrc_abs + 2;
    let mut resources = Vec::new();
    let mut bitmaps = Vec::new();
    let mut waves = Vec::new();

    loop {
        let type_id = read_u16_le(data, cursor)?;
        if type_id == 0 {
            break;
        }
        let count = read_u16_le(data, cursor + 2)? as usize;
        cursor += 8; // type_id (2) + count (2) + reserved (4)

        let type_name = if (type_id & 0x8000) == 0 {
            read_ne_pascal_string(data, rsrc_abs, type_id)
        } else {
            None
        };

        let mut kind = ResourceKind::from_ne_type_id(type_id);
        if let Some(ref name) = type_name
            && (name.eq_ignore_ascii_case("WAVE") || name.eq_ignore_ascii_case("WAV"))
        {
            kind = ResourceKind::WaveAudio;
        }

        for _ in 0..count {
            let rn_offset = (read_u16_le(data, cursor)? as usize) << align_shift;
            let rn_length = (read_u16_le(data, cursor + 2)? as usize) << align_shift;
            let rn_id = read_u16_le(data, cursor + 6)?;
            cursor += 12;

            let id_label = if (rn_id & 0x8000) != 0 {
                format!("#{}", rn_id & 0x7FFF)
            } else {
                read_ne_pascal_string(data, rsrc_abs, rn_id)
                    .unwrap_or_else(|| format!("0x{rn_id:04X}"))
            };

            let end = rn_offset.saturating_add(rn_length).min(data.len());
            let payload = data.get(rn_offset..end).unwrap_or(&[]);

            // Auto-detect RIFF WAVE payloads stored under custom resource types
            let effective_kind = if payload.len() >= 12
                && payload.starts_with(b"RIFF")
                && &payload[8..12] == b"WAVE"
            {
                ResourceKind::WaveAudio
            } else {
                kind
            };

            if effective_kind == ResourceKind::Bitmap
                && let Ok(decoded) = decode_dib_to_rgba(&id_label, payload)
            {
                bitmaps.push(decoded);
            } else if effective_kind == ResourceKind::WaveAudio && payload.starts_with(b"RIFF") {
                let riff_len = read_u32_le(payload, 4)
                    .map(|n| (n as usize).saturating_add(8).min(payload.len()))
                    .unwrap_or(payload.len());
                waves.push(ExtractedWave {
                    id: id_label.clone(),
                    wav_bytes: payload[..riff_len].to_vec(),
                });
            }

            resources.push(RawResource {
                kind: effective_kind,
                type_name: type_name.clone(),
                id: id_label,
                offset: rn_offset,
                length: end.saturating_sub(rn_offset),
            });
        }
    }

    Ok(ExtractedBundle {
        format: BinaryFormat::Win16Ne,
        resources,
        bitmaps,
        waves,
    })
}

/// Fallback scanner for 32-bit Win95/NT PE packs that embed RIFF `WAVE` resources.
fn parse_win32_pe_waves(data: &[u8]) -> Result<ExtractedBundle, ExtractError> {
    let mut waves = Vec::new();
    let mut resources = Vec::new();
    let mut pos = 0;

    while pos + 12 <= data.len() {
        if &data[pos..pos + 4] == b"RIFF" && &data[pos + 8..pos + 12] == b"WAVE" {
            let chunk_size = read_u32_le(data, pos + 4)? as usize;
            let total = chunk_size.saturating_add(8);
            if pos + total <= data.len() {
                let id = format!("pe_wave_{}", waves.len() + 1);
                waves.push(ExtractedWave {
                    id: id.clone(),
                    wav_bytes: data[pos..pos + total].to_vec(),
                });
                resources.push(RawResource {
                    kind: ResourceKind::WaveAudio,
                    type_name: Some("WAVE".to_string()),
                    id,
                    offset: pos,
                    length: total,
                });
                pos += total;
                continue;
            }
        }
        pos += 4;
    }

    Ok(ExtractedBundle {
        format: BinaryFormat::Win32Pe,
        resources,
        bitmaps: Vec::new(),
        waves,
    })
}

/// Decodes a headerless Windows `RT_BITMAP` DIB (`BITMAPINFOHEADER` + palette + rows) to RGBA8.
pub fn decode_dib_to_rgba(id: &str, dib: &[u8]) -> Result<DecodedBitmap, ExtractError> {
    if dib.len() < 40 {
        return Err(ExtractError::InvalidDib("DIB smaller than 40-byte header"));
    }
    let header_size = read_u32_le(dib, 0)? as usize;
    if header_size < 40 || header_size > dib.len() {
        return Err(ExtractError::InvalidDib("unsupported DIB header size"));
    }

    let width_i = read_i32_le(dib, 4)?;
    let height_i = read_i32_le(dib, 8)?;
    if width_i <= 0 || height_i == 0 || width_i > 4096 || height_i.unsigned_abs() > 4096 {
        return Err(ExtractError::InvalidDib("invalid DIB dimensions"));
    }
    let width = width_i as u32;
    let top_down = height_i < 0;
    let height = height_i.unsigned_abs();

    let bpp = read_u16_le(dib, 14)?;
    let compression = read_u32_le(dib, 16)?;
    if compression != 0 {
        return Err(ExtractError::InvalidDib(
            "compressed RLE DIB not yet supported",
        ));
    }
    let clr_used = read_u32_le(dib, 32)? as usize;

    let palette_entries = match bpp {
        1 | 4 | 8 => {
            if clr_used > 0 {
                clr_used
            } else {
                1usize << bpp
            }
        }
        24 | 32 => 0,
        _ => return Err(ExtractError::InvalidDib("unsupported DIB bit depth")),
    };

    let palette_off = header_size;
    let pixel_off = palette_off
        .checked_add(palette_entries * 4)
        .ok_or(ExtractError::InvalidDib("palette overflow"))?;
    if pixel_off > dib.len() {
        return Err(ExtractError::InvalidDib("DIB truncated before pixel array"));
    }

    let row_stride = ((width as usize * bpp as usize).div_ceil(32)) * 4;
    let required_end = pixel_off
        .checked_add(row_stride * height as usize)
        .ok_or(ExtractError::InvalidDib("pixel buffer overflow"))?;
    if required_end > dib.len() {
        return Err(ExtractError::InvalidDib("DIB pixel rows truncated"));
    }

    let mut rgba = vec![0u8; (width * height * 4) as usize];
    for out_y in 0..height {
        let src_row_idx = if top_down {
            out_y as usize
        } else {
            (height - 1 - out_y) as usize
        };
        let row = &dib[pixel_off + src_row_idx * row_stride..][..row_stride];

        for x in 0..width as usize {
            let (r, g, b, a) = match bpp {
                1 => {
                    let bit = (row[x / 8] >> (7 - (x % 8))) & 1;
                    read_palette_entry(dib, palette_off, bit as usize, palette_entries)
                }
                4 => {
                    let byte = row[x / 2];
                    let idx = if x % 2 == 0 { byte >> 4 } else { byte & 0x0F };
                    read_palette_entry(dib, palette_off, idx as usize, palette_entries)
                }
                8 => read_palette_entry(dib, palette_off, row[x] as usize, palette_entries),
                24 => (row[x * 3 + 2], row[x * 3 + 1], row[x * 3], 255),
                32 => {
                    let alpha = row[x * 4 + 3];
                    (
                        row[x * 4 + 2],
                        row[x * 4 + 1],
                        row[x * 4],
                        if alpha == 0 { 255 } else { alpha },
                    )
                }
                _ => unreachable!(),
            };

            let dst = ((out_y as usize * width as usize + x) * 4) as usize;
            rgba[dst] = r;
            rgba[dst + 1] = g;
            rgba[dst + 2] = b;
            rgba[dst + 3] = a;
        }
    }

    Ok(DecodedBitmap {
        id: id.to_string(),
        width,
        height,
        bits_per_pixel: bpp,
        rgba,
    })
}

fn read_palette_entry(
    dib: &[u8],
    palette_off: usize,
    idx: usize,
    count: usize,
) -> (u8, u8, u8, u8) {
    if idx >= count {
        return (0, 0, 0, 255);
    }
    let off = palette_off + idx * 4;
    // Windows RGBQUAD is stored B, G, R, Reserved
    (dib[off + 2], dib[off + 1], dib[off], 255)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_bitmap_and_wave_from_synthetic_win16_ne() {
        // Build a compact valid 16-bit NE executable with 1x 4bpp RT_BITMAP and 1x WAVE resource.
        let mut bin = vec![0u8; 512];
        // MZ stub pointing to NE header at 0x80
        bin[0..2].copy_from_slice(b"MZ");
        bin[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());

        // NE header at 0x80
        let ne = 0x80usize;
        bin[ne..ne + 2].copy_from_slice(b"NE");
        // Resource table relative offset = 0x40 (abs = 0xC0), resident names = 0x90
        bin[ne + 0x24..ne + 0x26].copy_from_slice(&0x40u16.to_le_bytes());
        bin[ne + 0x26..ne + 0x28].copy_from_slice(&0x90u16.to_le_bytes());

        // Resource table at 0xC0 with align_shift = 4 (16-byte sectors)
        let rt = 0xC0usize;
        bin[rt..rt + 2].copy_from_slice(&4u16.to_le_bytes());

        // Type 1: RT_BITMAP (0x8002), count = 1, payload at 0x120 (sector 0x12), len 0x70 (7 sectors)
        let mut c = rt + 2;
        bin[c..c + 2].copy_from_slice(&0x8002u16.to_le_bytes());
        bin[c + 2..c + 4].copy_from_slice(&1u16.to_le_bytes());
        c += 8;
        bin[c..c + 2].copy_from_slice(&0x0012u16.to_le_bytes()); // offset 0x120
        bin[c + 2..c + 4].copy_from_slice(&0x0007u16.to_le_bytes()); // length 0x70
        bin[c + 6..c + 8].copy_from_slice(&0x8001u16.to_le_bytes()); // ID #1
        c += 12;

        // Type 2: Named custom type "WAVE" at string rel offset 0x3A
        bin[c..c + 2].copy_from_slice(&0x003Au16.to_le_bytes());
        bin[c + 2..c + 4].copy_from_slice(&1u16.to_le_bytes());
        c += 8;
        bin[c..c + 2].copy_from_slice(&0x0019u16.to_le_bytes()); // offset 0x190
        bin[c + 2..c + 4].copy_from_slice(&0x0003u16.to_le_bytes()); // length 0x30
        bin[c + 6..c + 8].copy_from_slice(&0x8007u16.to_le_bytes()); // ID #7
        c += 12;

        // End of resource types (0x0000)
        bin[c..c + 2].copy_from_slice(&0u16.to_le_bytes());

        // Pascal string "WAVE" at rt + 0x3A
        bin[rt + 0x3A] = 4;
        bin[rt + 0x3B..rt + 0x3F].copy_from_slice(b"WAVE");

        // 2x2 4bpp DIB at 0x120 (40-byte header + 16*4=64-byte palette + 2*4=8-byte pixels = 112 = 0x70)
        let dib = 0x120usize;
        bin[dib..dib + 4].copy_from_slice(&40u32.to_le_bytes()); // biSize
        bin[dib + 4..dib + 8].copy_from_slice(&2i32.to_le_bytes()); // width = 2
        bin[dib + 8..dib + 12].copy_from_slice(&2i32.to_le_bytes()); // height = 2 (bottom-up)
        bin[dib + 12..dib + 14].copy_from_slice(&1u16.to_le_bytes()); // planes
        bin[dib + 14..dib + 16].copy_from_slice(&4u16.to_le_bytes()); // 4 bpp
        // Palette entry 1 = bright red (B=0, G=0, R=255)
        bin[dib + 40 + 4..dib + 40 + 8].copy_from_slice(&[0, 0, 255, 0]);
        // Palette entry 2 = pure white (255, 255, 255)
        bin[dib + 40 + 8..dib + 40 + 12].copy_from_slice(&[255, 255, 255, 0]);
        // Bottom row (out_y=1): indices (2, 1); Top row (out_y=0): indices (1, 2)
        bin[dib + 104] = 0x21;
        bin[dib + 108] = 0x12;

        // Minimal RIFF WAVE header at 0x190
        let wav = 0x190usize;
        bin[wav..wav + 4].copy_from_slice(b"RIFF");
        bin[wav + 4..wav + 8].copy_from_slice(&16u32.to_le_bytes());
        bin[wav + 8..wav + 12].copy_from_slice(b"WAVE");
        bin[wav + 12..wav + 24].copy_from_slice(b"fmt \x04\x00\x00\x00\x01\x00\x01\x00");

        let bundle = extract_from_bytes(&bin).expect("extract synthetic NE");
        assert_eq!(bundle.format, BinaryFormat::Win16Ne);
        assert_eq!(bundle.bitmaps.len(), 1);
        assert_eq!(bundle.waves.len(), 1);

        let bmp = &bundle.bitmaps[0];
        assert_eq!((bmp.width, bmp.height, bmp.bits_per_pixel), (2, 2, 4));
        // Top-left pixel (out_y=0, x=0) should be palette index 1 = red (255, 0, 0, 255)
        assert_eq!(&bmp.rgba[0..4], &[255, 0, 0, 255]);
        // Top-right pixel (out_y=0, x=1) should be palette index 2 = white (255, 255, 255, 255)
        assert_eq!(&bmp.rgba[4..8], &[255, 255, 255, 255]);
        assert_eq!(bundle.waves[0].id, "#7");
    }
}
