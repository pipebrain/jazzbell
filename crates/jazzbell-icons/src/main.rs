use std::fs;
use std::path::{Path, PathBuf};

use resvg::{tiny_skia, usvg};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("workspace root")
        .to_path_buf()
}

/// Renders an SVG at `2x` supersampling and box-downsamples to `target_size x target_size`
/// for ultra-clean anti-aliased edges even at 16x16 and 32x32.
fn render_svg_png(svg_bytes: &[u8], target_size: u32) -> Vec<u8> {
    let opts = usvg::Options::default();
    let resolvers = usvg::Resolvers::default();
    let tree = usvg::Tree::from_data(svg_bytes, &opts, &resolvers).expect("valid brand SVG");

    let supersample = if target_size <= 64 { 4 } else { 2 };
    let hi_size = target_size * supersample;

    let mut hi_pixmap = tiny_skia::Pixmap::new(hi_size, hi_size).expect("allocate hi-res pixmap");
    let svg_size = tree.size();
    let sx = hi_size as f32 / svg_size.width();
    let sy = hi_size as f32 / svg_size.height();
    let transform = tiny_skia::Transform::from_scale(sx, sy);

    resvg::render(&tree, transform, &mut hi_pixmap.as_mut());

    let mut out_pixmap =
        tiny_skia::Pixmap::new(target_size, target_size).expect("allocate output pixmap");
    let src = hi_pixmap.data();
    let dst = out_pixmap.data_mut();
    let area = (supersample * supersample) as u32;

    for y in 0..target_size {
        for x in 0..target_size {
            let mut r = 0u32;
            let mut g = 0u32;
            let mut b = 0u32;
            let mut a = 0u32;
            for dy in 0..supersample {
                for dx in 0..supersample {
                    let sx_i = x * supersample + dx;
                    let sy_i = y * supersample + dy;
                    let idx = ((sy_i * hi_size + sx_i) * 4) as usize;
                    r += src[idx] as u32;
                    g += src[idx + 1] as u32;
                    b += src[idx + 2] as u32;
                    a += src[idx + 3] as u32;
                }
            }
            let out_idx = ((y * target_size + x) * 4) as usize;
            dst[out_idx] = ((r + area / 2) / area) as u8;
            dst[out_idx + 1] = ((g + area / 2) / area) as u8;
            dst[out_idx + 2] = ((b + area / 2) / area) as u8;
            dst[out_idx + 3] = ((a + area / 2) / area) as u8;
        }
    }

    out_pixmap.encode_png().expect("encode PNG")
}

/// Packs multiple `(dimension, png_bytes)` frames into a standard Windows/Web `.ico` file.
fn build_ico(frames: &[(u32, &[u8])]) -> Vec<u8> {
    let count = frames.len() as u16;
    let header_len = 6 + (frames.len() * 16);
    let total_payload: usize = frames.iter().map(|(_, data)| data.len()).sum();
    let mut out = Vec::with_capacity(header_len + total_payload);

    // ICONDIR header: reserved=0, type=1 (icon), count
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = header_len as u32;
    for &(dim, png) in frames {
        let dim_byte = if dim >= 256 { 0u8 } else { dim as u8 };
        out.push(dim_byte); // width
        out.push(dim_byte); // height
        out.push(0); // palette colors (0 for truecolor PNG)
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // color planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(png.len() as u32).to_le_bytes()); // byte size
        out.extend_from_slice(&offset.to_le_bytes()); // file offset
        offset += png.len() as u32;
    }

    for &(_, png) in frames {
        out.extend_from_slice(png);
    }
    out
}

fn main() {
    let root = workspace_root();
    let brand_dir = root.join("assets/brand");
    let web_dir = root.join("web");
    let icons_dir = web_dir.join("icons");
    fs::create_dir_all(&icons_dir).expect("create web/icons");

    let logo_svg = fs::read(brand_dir.join("logo.svg")).expect("read logo.svg");
    let apple_svg = fs::read(brand_dir.join("logo-apple.svg")).expect("read logo-apple.svg");
    let maskable_svg =
        fs::read(brand_dir.join("logo-maskable.svg")).expect("read logo-maskable.svg");
    let favicon_svg = fs::read(brand_dir.join("favicon.svg")).expect("read favicon.svg");

    // Copy vector icons directly for modern browsers & UI header
    fs::write(web_dir.join("favicon.svg"), &favicon_svg).expect("write web/favicon.svg");
    fs::write(icons_dir.join("logo.svg"), &logo_svg).expect("write web/icons/logo.svg");

    // Favicon PNGs + multi-size favicon.ico
    let fav_16 = render_svg_png(&favicon_svg, 16);
    let fav_32 = render_svg_png(&favicon_svg, 32);
    let fav_48 = render_svg_png(&favicon_svg, 48);
    fs::write(icons_dir.join("favicon-16x16.png"), &fav_16).expect("write favicon-16x16.png");
    fs::write(icons_dir.join("favicon-32x32.png"), &fav_32).expect("write favicon-32x32.png");
    let ico = build_ico(&[(16, &fav_16), (32, &fav_32), (48, &fav_48)]);
    fs::write(web_dir.join("favicon.ico"), ico).expect("write web/favicon.ico");

    // iOS / iPadOS opaque 180x180 Apple Touch Icon
    let apple_180 = render_svg_png(&apple_svg, 180);
    fs::write(icons_dir.join("apple-touch-icon.png"), apple_180)
        .expect("write apple-touch-icon.png");

    // Standard PWA / Android / Desktop icons ("purpose": "any")
    let icon_192 = render_svg_png(&logo_svg, 192);
    let icon_512 = render_svg_png(&logo_svg, 512);
    fs::write(icons_dir.join("icon-192.png"), icon_192).expect("write icon-192.png");
    fs::write(icons_dir.join("icon-512.png"), icon_512).expect("write icon-512.png");

    // Android Adaptive / Maskable PWA icons ("purpose": "maskable", 80% W3C safe zone)
    let mask_192 = render_svg_png(&maskable_svg, 192);
    let mask_512 = render_svg_png(&maskable_svg, 512);
    fs::write(icons_dir.join("icon-maskable-192.png"), mask_192)
        .expect("write icon-maskable-192.png");
    fs::write(icons_dir.join("icon-maskable-512.png"), mask_512)
        .expect("write icon-maskable-512.png");

    println!(
        "Generated full JazzBell icon suite in {}",
        web_dir.display()
    );
}
