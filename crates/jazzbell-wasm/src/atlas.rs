//! Clean-room 1992 freeware pixel-art sprite atlas (`Classic` mode) and
//! dynamic runtime bitmap packer (`Original` mode from user-supplied `JEZZBALL.EXE`).
//!
//! Atlas layout: `256 x 128` RGBA8 (`8 x 4` grid of `32 x 32` tiles):
//! - Row 0 (`y = 0..32`): Clean-room Classic tiles:
//!   - `(0, 0)`: Active dark Bayer-dithered chamber cell
//!   - `(1, 0)`: Captured pitch-black void cell
//!   - `(2, 0)`: Win3.1 beveled `#C0C0C0` silver-gray wall brick
//!   - `(3, 0)`: Primary growing ray segment (1992 Crimson Red)
//!   - `(4, 0)`: Opposite growing ray segment (1992 Cobalt Blue)
//!   - `(5, 0)`: Classic pixel-art aiming crosshair
//! - Row 1 (`y = 32..64`, cols `0..8`): Clean-room Classic 8-frame pixel-art rotating striped atom
//! - Row 2 (`y = 64..96`, cols `0..6`): `Original` mode tile slots (populated from `JEZZBALL.EXE`)
//! - Row 3 (`y = 96..128`, cols `0..8`): `Original` mode atom sprite frames (populated from `JEZZBALL.EXE`)

use jazzbell_extract::DecodedBitmap;

pub const ATLAS_W: usize = 256;
pub const ATLAS_H: usize = 128;
pub const TILE_SIZE: usize = 32;

pub struct SpriteAtlas {
    pub rgba: Vec<u8>,
}

impl SpriteAtlas {
    pub fn new_cleanroom() -> Self {
        let mut atlas = Self {
            rgba: vec![0u8; ATLAS_W * ATLAS_H * 4],
        };
        atlas.paint_cleanroom_classic();
        // Seed Original rows (2..4) with cleanroom defaults until JEZZBALL.EXE is imported
        atlas.copy_row(0, 2);
        atlas.copy_row(1, 3);
        atlas
    }

    #[inline]
    pub fn tile_uv(col: usize, row: usize) -> (f32, f32) {
        ((col as f32) / 8.0, (row as f32) / 4.0)
    }

    fn set_px(&mut self, x: usize, y: usize, c: [u8; 4]) {
        if x < ATLAS_W && y < ATLAS_H {
            let idx = (y * ATLAS_W + x) * 4;
            self.rgba[idx..idx + 4].copy_from_slice(&c);
        }
    }

    /// Sets a `2x2` chunky retro pixel inside a `32x32` tile using `16x16` logical pixel coords.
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
        let bx = tile_col * TILE_SIZE + lx * 2;
        let by = tile_row * TILE_SIZE + ly * 2;
        for dy in 0..2 {
            for dx in 0..2 {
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
        if bitmaps.is_empty() {
            return 0;
        }

        let mut populated = 0usize;
        let mut atom_frames_filled = 0usize;
        let mut tile_slots_filled = 0usize;

        for bmp in bitmaps {
            let w = bmp.width as usize;
            let h = bmp.height as usize;
            if w < 4 || h < 4 {
                continue;
            }

            let has_red_and_white = bitmap_has_red_and_white(bmp);

            // Multi-frame horizontal or vertical sprite strip (e.g. rotating atom sheet in JEZZBALL.EXE)
            if has_red_and_white && w >= h * 2 && (8..=64).contains(&h) {
                let frames = (w / h).min(8);
                for f in 0..frames {
                    self.blit_subrect_to_tile(bmp, f * h, 0, h, h, f, 3, true);
                    populated += 1;
                }
                // Fill remaining of the 8 rotation slots by cycling extracted frames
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
                // Mirror across remaining slots if fewer than 8 individual atom bitmaps exist
                for f in atom_frames_filled..8 {
                    let src_col = f % atom_frames_filled;
                    self.copy_tile(src_col, 3, f, 3);
                }
            } else if (4..=64).contains(&w) && (4..=64).contains(&h) && tile_slots_filled < 5 {
                // Map extracted small tiles onto Original wall / grid / builder slots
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
            rgba,
        };

        let packed = atlas.pack_original_bitmaps(&[strip]);
        assert_eq!(packed, 2);

        // Corner of Original atom frame 0 (col=0, row=3) should be colorkeyed transparent (alpha=0)
        let corner_orig = ((3 * TILE_SIZE) * ATLAS_W) * 4;
        assert_eq!(atlas.rgba[corner_orig + 3], 0);
    }
}
