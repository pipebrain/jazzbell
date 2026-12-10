//! Clean-room 1992 freeware pixel-art sprite atlas (`Classic` mode) and
//! dynamic runtime bitmap packer (`Original` mode from user-supplied `JEZZBALL.EXE`).
//!
//! Atlas layout: `768 x 192` RGBA8 (`16 x 4` grid of `48 x 48` tiles; `LCM(16, 12) = 48` gives
//! distortion-free `3x3` integer scaling for `16x16` Classic tiles and `3x4` integer scaling for
//! authentic `16x12` `JEZZ-NEW` tiles, while `768 * 4 = 3072` aligns cleanly to 256-byte GPU rows):
//! - Row 0 (`y = 0..48`): Clean-room Classic tiles (`(0..6, 0)`)
//! - Row 1 (`y = 48..96`, cols `0..8`): Clean-room Classic 8-frame pixel-art rotating striped atom
//! - Row 2 (`y = 96..144`, cols `0..6`): `Original` mode tile slots (populated from `JEZZBALL.EXE`)
//! - Row 3 (`y = 144..192`, cols `0..11`): `Original` mode atom sprite frames (all 11 frames from `JEZZ-NEW`)

use jazzbell_extract::DecodedBitmap;

pub const ATLAS_COLS: usize = 16;
pub const ATLAS_ROWS: usize = 4;
pub const TILE_SIZE: usize = 48;
pub const ATLAS_W: usize = ATLAS_COLS * TILE_SIZE;
pub const ATLAS_H: usize = ATLAS_ROWS * TILE_SIZE;

pub struct SpriteAtlas {
    pub rgba: Vec<u8>,
    pub original_atom_frames: usize,
}

impl SpriteAtlas {
    pub fn new_cleanroom() -> Self {
        let mut atlas = Self {
            rgba: vec![0u8; ATLAS_W * ATLAS_H * 4],
            original_atom_frames: 8,
        };
        atlas.paint_cleanroom_classic();
        // Seed Original rows (2..4) with cleanroom defaults until JEZZBALL.EXE is imported
        atlas.copy_row(0, 2);
        atlas.copy_row(1, 3);
        atlas
    }

    #[inline]
    pub fn tile_uv(col: usize, row: usize) -> (f32, f32) {
        (
            (col as f32) / (ATLAS_COLS as f32),
            (row as f32) / (ATLAS_ROWS as f32),
        )
    }

    fn set_px(&mut self, x: usize, y: usize, c: [u8; 4]) {
        if x < ATLAS_W && y < ATLAS_H {
            let idx = (y * ATLAS_W + x) * 4;
            self.rgba[idx..idx + 4].copy_from_slice(&c);
        }
    }

    /// Sets a `3x3` chunky retro pixel inside a `48x48` tile using `16x16` logical pixel coords.
    fn set_tile_px16(
        &mut self,
        tile_col: usize,
        tile_row: usize,
        lx: usize,
        ly: usize,
        c: [u8; 4],
    ) {
        if lx >= 16 || ly >= 16 {
            return;
        }
        let bx = tile_col * TILE_SIZE + lx * 3;
        let by = tile_row * TILE_SIZE + ly * 3;
        for dy in 0..3 {
            for dx in 0..3 {
                self.set_px(bx + dx, by + dy, c);
            }
        }
    }

    fn copy_row(&mut self, src_row: usize, dst_row: usize) {
        let row_bytes = ATLAS_W * TILE_SIZE * 4;
        let src_start = src_row * row_bytes;
        let dst_start = dst_row * row_bytes;
        self.rgba
            .copy_within(src_start..src_start + row_bytes, dst_start);
    }

    fn paint_cleanroom_classic(&mut self) {
        // (0, 0): Classic Active Chamber Cell (1992 dark slate dither + crisp 1px grid lines)
        for y in 0..16 {
            for x in 0..16 {
                let c = if x == 0 || y == 0 {
                    [0x34, 0x3A, 0x46, 0xFF]
                } else if x == 15 || y == 15 {
                    [0x11, 0x13, 0x18, 0xFF]
                } else if (x + y) % 2 == 0 {
                    [0x20, 0x24, 0x2C, 0xFF]
                } else {
                    [0x1B, 0x1E, 0x26, 0xFF]
                };
                self.set_tile_px16(0, 0, x, y, c);
            }
        }

        // (1, 0): Classic Captured Cell (pitch-black containment void)
        for y in 0..16 {
            for x in 0..16 {
                let c = if (x == 0 || y == 0) && (x + y) % 4 == 0 {
                    [0x10, 0x12, 0x16, 0xFF]
                } else {
                    [0x03, 0x03, 0x05, 0xFF]
                };
                self.set_tile_px16(1, 0, x, y, c);
            }
        }

        // (2, 0): Classic Win3.1 Beveled Silver-Gray Wall Block (#C0C0C0 + #FFFFFF / #808080 3D bevel)
        for y in 0..16 {
            for x in 0..16 {
                let c = if x == 15 || y == 15 {
                    [0x28, 0x28, 0x28, 0xFF] // outer dark hairline
                } else if x <= 1 || y <= 1 {
                    [0xFF, 0xFF, 0xFF, 0xFF] // Win3.1 raised top-left highlight
                } else if x == 14 || y == 14 || x == 13 || y == 13 {
                    [0x80, 0x80, 0x80, 0xFF] // Win3.1 bottom-right shadow
                } else if (x == 3 || x == 11) && (y == 3 || y == 11) {
                    [0x80, 0x80, 0x80, 0xFF] // subtle corner rivets
                } else if (x == 4 || x == 12) && (y == 4 || y == 12) {
                    [0xEA, 0xEA, 0xEA, 0xFF]
                } else {
                    [0xC0, 0xC0, 0xC0, 0xFF] // classic Win16 silver face
                };
                self.set_tile_px16(2, 0, x, y, c);
            }
        }

        // (3, 0): Classic Primary Growing Wall Bar (1992 Crimson Red)
        self.paint_builder_tile(
            3,
            0,
            [0xFF, 0x80, 0x88, 0xFF],
            [0xDF, 0x08, 0x20, 0xFF],
            [0x7C, 0x00, 0x0C, 0xFF],
        );

        // (4, 0): Classic Opposite Growing Wall Bar (1992 Cobalt Blue)
        self.paint_builder_tile(
            4,
            0,
            [0x80, 0xB4, 0xFF, 0xFF],
            [0x14, 0x48, 0xDF, 0xFF],
            [0x08, 0x1C, 0x7A, 0xFF],
        );

        // (5, 0): Classic Win16 Pixel Crosshair Reticle
        for y in 0..16 {
            for x in 0..16 {
                let on_cross = ((x == 7 || x == 8) && !(6..=9).contains(&y))
                    || ((y == 7 || y == 8) && !(6..=9).contains(&x));
                let on_outline = ((x >= 6 && x <= 9) && (y <= 10 && y >= 5))
                    || ((x == 6 || x == 9) && !(5..=10).contains(&y))
                    || ((y == 6 || y == 9) && !(5..=10).contains(&x));
                let c = if on_cross && (2..=13).contains(&x) && (2..=13).contains(&y) {
                    [0xFF, 0xFF, 0xFF, 0xF0]
                } else if on_outline && (1..=14).contains(&x) && (1..=14).contains(&y) {
                    [0x00, 0x00, 0x00, 0xB0]
                } else {
                    [0, 0, 0, 0]
                };
                self.set_tile_px16(5, 0, x, y, c);
            }
        }

        // Row 1: 8 frames of Clean-Room 1992 VGA Pixel-Art Red & White Striped Atom
        let bayer2 = [[0.0f32, 0.5], [0.75, 0.25]];
        for frame in 0..8 {
            let phase = (frame as f32 / 8.0) * std::f32::consts::TAU;
            for y in 0..16 {
                for x in 0..16 {
                    let fx = (x as f32 + 0.5 - 8.0) / 7.2;
                    let fy = (y as f32 + 0.5 - 8.0) / 7.2;
                    let r2 = fx * fx + fy * fy;
                    if r2 > 1.04 {
                        self.set_tile_px16(frame, 1, x, y, [0, 0, 0, 0]);
                        continue;
                    }
                    // Crisp 1px black pixel outline around the 16x16 ball
                    if r2 > 0.80 {
                        self.set_tile_px16(frame, 1, x, y, [0x08, 0x08, 0x0C, 0xFF]);
                        continue;
                    }

                    // Upper-left crisp 2-pixel white specular glint
                    if (x == 5 && y == 4) || (x == 4 && y == 5) || (x == 5 && y == 5) {
                        self.set_tile_px16(frame, 1, x, y, [0xFF, 0xFF, 0xFF, 0xFF]);
                        continue;
                    }

                    let z = (1.0 - r2).max(0.0).sqrt();
                    let tilted = fx * -0.45 + fy * 0.89 - (1.0 - z) * 0.22;
                    let is_red = (tilted * 6.6 + phase).sin() >= 0.0;

                    // Directional light + Bayer 2x2 pixel dithering in classic 16-color VGA palette
                    let light = (-0.52 * fx - 0.55 * fy + 0.65 * z).clamp(0.0, 1.0);
                    let thresh = bayer2[y & 1][x & 1];
                    let c = if is_red {
                        if light > 0.48 + (thresh - 0.35) * 0.28 {
                            [0xFF, 0x10, 0x18, 0xFF] // VGA bright red
                        } else {
                            [0x88, 0x00, 0x08, 0xFF] // VGA dark maroon shadow
                        }
                    } else if light > 0.56 + (thresh - 0.35) * 0.25 {
                        [0xFF, 0xFF, 0xFF, 0xFF] // VGA pure white
                    } else if light > 0.28 + (thresh - 0.35) * 0.22 {
                        [0xC0, 0xC0, 0xC0, 0xFF] // VGA silver
                    } else {
                        [0x80, 0x80, 0x80, 0xFF] // VGA shadow gray
                    };
                    self.set_tile_px16(frame, 1, x, y, c);
                }
            }
        }
    }

    fn paint_builder_tile(
        &mut self,
        tile_col: usize,
        tile_row: usize,
        hi: [u8; 4],
        mid: [u8; 4],
        lo: [u8; 4],
    ) {
        for y in 0..16 {
            for x in 0..16 {
                let c = if x == 0 || y == 0 || x == 15 || y == 15 {
                    [0x10, 0x10, 0x14, 0xFF]
                } else if x == 1 || y == 1 {
                    hi
                } else if x == 14 || y == 14 {
                    lo
                } else if (7..=8).contains(&x) && (7..=8).contains(&y) {
                    [0xFF, 0xFF, 0xFF, 0xFF]
                } else if (x + y) % 4 == 0 {
                    hi
                } else {
                    mid
                };
                self.set_tile_px16(tile_col, tile_row, x, y, c);
            }
        }
    }

    /// Packs decoded `RT_BITMAP` resources from `JEZZBALL.EXE` into rows 2 & 3 (`Original` mode).
    /// Returns the number of Original sprite/tile slots populated from the binary.
    pub fn pack_original_bitmaps(&mut self, bitmaps: &[DecodedBitmap]) -> usize {
        // Reset Original rows to clean-room fallback before overlaying extracted bitmaps
        self.copy_row(0, 2);
        self.copy_row(1, 3);
        self.original_atom_frames = 8;
        if bitmaps.is_empty() {
            return 0;
        }

        // First priority: authentic 1992 18x2 composite sprite sheet (e.g. `JEZZ-NEW` 288x24 = 18x2 of 16x12)
        for bmp in bitmaps {
            if bmp.is_icon {
                continue;
            }
            let w = bmp.width as usize;
            let h = bmp.height as usize;
            if w >= 18 * 8
                && h >= 2 * 8
                && w.is_multiple_of(18)
                && h.is_multiple_of(2)
                && (bmp.id.to_ascii_uppercase().contains("JEZZ") || (w / 18) * 3 == (h / 2) * 4)
            {
                return self.pack_jezz_18x2_sheet(bmp, w / 18, h / 2);
            }
        }

        let mut populated = 0usize;
        let mut atom_frames_filled = 0usize;
        let mut tile_slots_filled = 0usize;

        for bmp in bitmaps {
            if bmp.is_icon {
                continue;
            }
            let w = bmp.width as usize;
            let h = bmp.height as usize;
            if w < 4 || h < 4 {
                continue;
            }

            let has_red_and_white = bitmap_has_red_and_white(bmp);

            // Multi-frame horizontal or vertical sprite strip
            if has_red_and_white && w >= h * 2 && (8..=64).contains(&h) {
                let frames = (w / h).min(8);
                for f in 0..frames {
                    self.blit_subrect_to_tile(bmp, f * h, 0, h, h, f, 3, true);
                    populated += 1;
                }
                for f in frames..8 {
                    let src_f = f % frames;
                    self.blit_subrect_to_tile(bmp, src_f * h, 0, h, h, f, 3, true);
                }
                atom_frames_filled = 8;
            } else if has_red_and_white && h >= w * 2 && (8..=64).contains(&w) {
                let frames = (h / w).min(8);
                for f in 0..frames {
                    self.blit_subrect_to_tile(bmp, 0, f * w, w, w, f, 3, true);
                    populated += 1;
                }
                for f in frames..8 {
                    let src_f = f % frames;
                    self.blit_subrect_to_tile(bmp, 0, src_f * w, w, w, f, 3, true);
                }
                atom_frames_filled = 8;
            } else if has_red_and_white && atom_frames_filled < 8 && (8..=64).contains(&w) {
                self.blit_subrect_to_tile(bmp, 0, 0, w, h, atom_frames_filled, 3, true);
                atom_frames_filled += 1;
                populated += 1;
                for f in atom_frames_filled..8 {
                    let src_col = f % atom_frames_filled;
                    self.copy_tile(src_col, 3, f, 3);
                }
            } else if (4..=64).contains(&w) && (4..=64).contains(&h) && tile_slots_filled < 5 {
                let target_slot = match tile_slots_filled {
                    0 => 2, // Wall block first
                    1 => 0, // Active grid background
                    2 => 3, // Red builder bar
                    3 => 4, // Blue builder bar
                    _ => 1, // Captured tile
                };
                self.blit_subrect_to_tile(bmp, 0, 0, w, h, target_slot, 2, false);
                tile_slots_filled += 1;
                populated += 1;
            }
        }

        populated
    }

    /// Unpacks the 1992 `JEZZ-NEW` `18 x 2` tile sheet (`tw x th`, e.g. `16 x 12` in `288 x 24`):
    /// - `(0, 0)`: Active chamber checkerboard cell -> `(0, 2)`
    /// - `(16, 1)`: Captured pitch-black void cell -> `(1, 2)`
    /// - `(16, 0)`: 2-rivet beveled silver wall brick -> `(2, 2)`
    /// - `(17, 0)`: 2-rivet Crimson Red builder brick -> `(3, 2)`
    /// - `(17, 1)`: 2-rivet Cobalt Blue builder brick -> `(4, 2)`
    /// - `Cols 1..=11` (Rows 0 & 1): 11 rotating atom frames pre-composited over `(0, 0)` and `(0, 1)`.
    ///   Taking the union pixel difference against both background phases recovers a lossless alpha mask!
    fn pack_jezz_18x2_sheet(&mut self, bmp: &DecodedBitmap, tw: usize, th: usize) -> usize {
        self.blit_subrect_to_tile(bmp, 0, 0, tw, th, 0, 2, false);
        self.blit_subrect_to_tile(bmp, 16 * tw, th, tw, th, 1, 2, false);
        self.blit_subrect_to_tile(bmp, 16 * tw, 0, tw, th, 2, 2, false);
        self.blit_subrect_to_tile(bmp, 17 * tw, 0, tw, th, 3, 2, false);
        self.blit_subrect_to_tile(bmp, 17 * tw, th, tw, th, 4, 2, false);

        let bw = bmp.width as usize;
        let px_rgb = |x: usize, y: usize| -> [u8; 3] {
            let i = (y * bw + x) * 4;
            [bmp.rgba[i], bmp.rgba[i + 1], bmp.rgba[i + 2]]
        };

        let mut fg_mask = vec![false; tw * th];
        for ly in 0..th {
            let bg0 = (0..tw).map(|lx| px_rgb(lx, ly)).collect::<Vec<_>>();
            let bg1 = (0..tw).map(|lx| px_rgb(lx, th + ly)).collect::<Vec<_>>();
            for lx in 0..tw {
                fg_mask[ly * tw + lx] = (1..=11).any(|f| {
                    px_rgb(f * tw + lx, ly) != bg0[lx] || px_rgb(f * tw + lx, th + ly) != bg1[lx]
                });
            }
        }

        for f in 1..=11 {
            let dst_col = f - 1;
            for ty in 0..TILE_SIZE {
                let ly = (ty * th) / TILE_SIZE;
                for tx in 0..TILE_SIZE {
                    let lx = (tx * tw) / TILE_SIZE;
                    let px = if fg_mask[ly * tw + lx] {
                        let bg0 = px_rgb(lx, ly);
                        let p0 = px_rgb(f * tw + lx, ly);
                        let rgb = if p0 != bg0 {
                            p0
                        } else {
                            px_rgb(f * tw + lx, th + ly)
                        };
                        [rgb[0], rgb[1], rgb[2], 255]
                    } else {
                        [0, 0, 0, 0]
                    };
                    self.set_px(dst_col * TILE_SIZE + tx, 3 * TILE_SIZE + ty, px);
                }
            }
        }

        self.original_atom_frames = 11;
        16
    }

    fn copy_tile(&mut self, sc: usize, sr: usize, dc: usize, dr: usize) {
        for y in 0..TILE_SIZE {
            for x in 0..TILE_SIZE {
                let sidx = ((sr * TILE_SIZE + y) * ATLAS_W + (sc * TILE_SIZE + x)) * 4;
                let px = [
                    self.rgba[sidx],
                    self.rgba[sidx + 1],
                    self.rgba[sidx + 2],
                    self.rgba[sidx + 3],
                ];
                self.set_px(dc * TILE_SIZE + x, dr * TILE_SIZE + y, px);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_subrect_to_tile(
        &mut self,
        bmp: &DecodedBitmap,
        sx: usize,
        sy: usize,
        sw: usize,
        sh: usize,
        tile_col: usize,
        tile_row: usize,
        colorkey_corner: bool,
    ) {
        let bw = bmp.width as usize;
        let corner_idx = (sy * bw + sx) * 4;
        let key = [
            bmp.rgba[corner_idx],
            bmp.rgba[corner_idx + 1],
            bmp.rgba[corner_idx + 2],
        ];

        for ty in 0..TILE_SIZE {
            let src_y = sy + (ty * sh) / TILE_SIZE;
            for tx in 0..TILE_SIZE {
                let src_x = sx + (tx * sw) / TILE_SIZE;
                let idx = (src_y * bw + src_x) * 4;
                let mut px = [
                    bmp.rgba[idx],
                    bmp.rgba[idx + 1],
                    bmp.rgba[idx + 2],
                    bmp.rgba[idx + 3],
                ];
                if colorkey_corner && px[0] == key[0] && px[1] == key[1] && px[2] == key[2] {
                    px[3] = 0;
                }
                self.set_px(tile_col * TILE_SIZE + tx, tile_row * TILE_SIZE + ty, px);
            }
        }
    }
}

fn bitmap_has_red_and_white(bmp: &DecodedBitmap) -> bool {
    let mut reds = 0usize;
    let mut whites = 0usize;
    for chunk in bmp.rgba.chunks_exact(4) {
        if chunk[0] > 170 && chunk[1] < 70 && chunk[2] < 70 {
            reds += 1;
        } else if chunk[0] > 200 && chunk[1] > 200 && chunk[2] > 200 {
            whites += 1;
        }
    }
    reds >= 6 && whites >= 6
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanroom_atlas_and_original_strip_packing_populate_pixels() {
        let mut atlas = SpriteAtlas::new_cleanroom();
        // Verify Win3.1 silver wall tile (col=2, row=0) center pixel is #C0C0C0
        let cx = 2 * TILE_SIZE + 16;
        let cy = 16;
        let idx = (cy * ATLAS_W + cx) * 4;
        assert_eq!(&atlas.rgba[idx..idx + 4], &[0xC0, 0xC0, 0xC0, 0xFF]);

        // Synthetic 32x16 2-frame red-and-white atom strip with black (0,0,0) corner colorkey
        let mut rgba = vec![0u8; 32 * 16 * 4];
        for y in 0..16 {
            for x in 0..32 {
                let p = (y * 32 + x) * 4;
                if (4..12).contains(&(x % 16)) && (4..12).contains(&y) {
                    if y % 2 == 0 {
                        rgba[p..p + 4].copy_from_slice(&[240, 20, 20, 255]);
                    } else {
                        rgba[p..p + 4].copy_from_slice(&[250, 250, 250, 255]);
                    }
                } else {
                    rgba[p..p + 4].copy_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
        let strip = DecodedBitmap {
            id: "#100".to_string(),
            width: 32,
            height: 16,
            bits_per_pixel: 8,
            is_icon: false,
            rgba,
        };

        let packed = atlas.pack_original_bitmaps(&[strip]);
        assert_eq!(packed, 2);
        assert_eq!(atlas.original_atom_frames, 8);

        // Corner of Original atom frame 0 (col=0, row=3) should be colorkeyed transparent (alpha=0)
        let corner_orig = ((3 * TILE_SIZE) * ATLAS_W) * 4;
        assert_eq!(atlas.rgba[corner_orig + 3], 0);
    }

    #[test]
    fn unpacks_18x2_composite_sheet_with_11_differential_atom_frames() {
        let (tw, th) = (16usize, 12usize);
        let (w, h) = (18 * tw, 2 * th);
        let mut rgba = vec![0u8; w * h * 4];

        // Paint two distinct background grids in (0, 0) and (0, 1) and replicate across cols 1..=11
        for ry in 0..2 {
            for ly in 0..th {
                for lx in 0..tw {
                    let bg = if (lx + ly + ry) % 2 == 0 {
                        [0xC0, 0xC0, 0xC0, 255]
                    } else {
                        [0x80, 0x80, 0x80, 255]
                    };
                    for col in 0..=11 {
                        let p = ((ry * th + ly) * w + (col * tw + lx)) * 4;
                        rgba[p..p + 4].copy_from_slice(&bg);
                    }
                }
            }
        }
        // Paint central 8x6 ball across frames 1..=11 (including #808080 shading in frame 11!)
        for f in 1..=11 {
            let c = if f == 11 {
                [0x80, 0x80, 0x80, 255]
            } else {
                [0xFF, 0x00, 0x00, 255]
            };
            for ry in 0..2 {
                for ly in 3..9 {
                    for lx in 4..12 {
                        let p = ((ry * th + ly) * w + (f * tw + lx)) * 4;
                        rgba[p..p + 4].copy_from_slice(&c);
                    }
                }
            }
        }
        // Paint riveted silver wall at (16, 0) and red builder at (17, 0)
        for ly in 0..th {
            for lx in 0..tw {
                let pw = (ly * w + (16 * tw + lx)) * 4;
                rgba[pw..pw + 4].copy_from_slice(&[0xC0, 0xC0, 0xC0, 255]);
                let pr = (ly * w + (17 * tw + lx)) * 4;
                rgba[pr..pr + 4].copy_from_slice(&[0xFF, 0x00, 0x00, 255]);
            }
        }

        let sheet = DecodedBitmap {
            id: "JEZZ-NEW".to_string(),
            width: w as u32,
            height: h as u32,
            bits_per_pixel: 4,
            is_icon: false,
            rgba,
        };
        let mut atlas = SpriteAtlas::new_cleanroom();
        let slots = atlas.pack_original_bitmaps(&[sheet]);
        assert_eq!(slots, 16);
        assert_eq!(atlas.original_atom_frames, 11);

        // Corner of frame 11 (col 10, row 3) is transparent, while center is opaque #808080 (recovered by union mask!)
        let corner = (3 * TILE_SIZE * ATLAS_W + 10 * TILE_SIZE) * 4;
        assert_eq!(atlas.rgba[corner + 3], 0);
        let center = ((3 * TILE_SIZE + 24) * ATLAS_W + (10 * TILE_SIZE + 24)) * 4;
        assert_eq!(&atlas.rgba[center..center + 4], &[0x80, 0x80, 0x80, 255]);
    }
}
