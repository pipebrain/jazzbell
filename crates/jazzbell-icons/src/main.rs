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

/// Renders an SVG at `2x` or `4x` supersampling and box-downsamples to `target_w x target_h`
/// in premultiplied RGBA space for crisp anti-aliased edges at every icon resolution.
fn render_svg_png_rect(svg_bytes: &[u8], target_w: u32, target_h: u32) -> Vec<u8> {
    let opts = usvg::Options::default();
    let resolvers = usvg::Resolvers::default();
    let tree = usvg::Tree::from_data(svg_bytes, &opts, &resolvers).expect("valid brand SVG");

    let supersample = if target_w.max(target_h) <= 64 { 4 } else { 2 };
    let hi_w = target_w * supersample;
    let hi_h = target_h * supersample;

    let mut hi_pixmap = tiny_skia::Pixmap::new(hi_w, hi_h).expect("allocate hi-res pixmap");
    let svg_size = tree.size();
    let sx = hi_w as f32 / svg_size.width();
    let sy = hi_h as f32 / svg_size.height();
    let transform = tiny_skia::Transform::from_scale(sx, sy);

    resvg::render(&tree, transform, &mut hi_pixmap.as_mut());

    let mut out_pixmap =
        tiny_skia::Pixmap::new(target_w, target_h).expect("allocate output pixmap");
    let src = hi_pixmap.data();
    let dst = out_pixmap.data_mut();
    let area = supersample * supersample;

    for y in 0..target_h {
        for x in 0..target_w {
            let mut r = 0u32;
            let mut g = 0u32;
            let mut b = 0u32;
            let mut a = 0u32;
            for dy in 0..supersample {
                for dx in 0..supersample {
                    let sx_i = x * supersample + dx;
                    let sy_i = y * supersample + dy;
                    let idx = ((sy_i * hi_w + sx_i) * 4) as usize;
                    r += src[idx] as u32;
                    g += src[idx + 1] as u32;
                    b += src[idx + 2] as u32;
                    a += src[idx + 3] as u32;
                }
            }
            let out_idx = ((y * target_w + x) * 4) as usize;
            dst[out_idx] = ((r + area / 2) / area) as u8;
            dst[out_idx + 1] = ((g + area / 2) / area) as u8;
            dst[out_idx + 2] = ((b + area / 2) / area) as u8;
            dst[out_idx + 3] = ((a + area / 2) / area) as u8;
        }
    }

    out_pixmap.encode_png().expect("encode PNG")
}

fn render_svg_png(svg_bytes: &[u8], size: u32) -> Vec<u8> {
    render_svg_png_rect(svg_bytes, size, size)
}

/// Packs multiple `(dimension, png_bytes)` frames into a standard multi-layer `.ico` file.
fn build_ico(frames: &[(u32, &[u8])]) -> Vec<u8> {
    let count = frames.len() as u16;
    let header_len = 6 + (frames.len() * 16);
    let total_payload: usize = frames.iter().map(|(_, data)| data.len()).sum();
    let mut out = Vec::with_capacity(header_len + total_payload);

    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = header_len as u32;
    for &(dim, png) in frames {
        let dim_byte = if dim >= 256 { 0u8 } else { dim as u8 };
        out.push(dim_byte);
        out.push(dim_byte);
        out.push(0);
        out.push(0);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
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
    let pinned_svg =
        fs::read(brand_dir.join("safari-pinned-tab.svg")).expect("read safari-pinned-tab.svg");
    let og_svg = fs::read(brand_dir.join("og-card.svg")).expect("read og-card.svg");

    // Vector icons
    fs::write(web_dir.join("favicon.svg"), &favicon_svg).expect("write web/favicon.svg");
    fs::write(icons_dir.join("logo.svg"), &logo_svg).expect("write web/icons/logo.svg");
    fs::write(icons_dir.join("safari-pinned-tab.svg"), &pinned_svg)
        .expect("write safari-pinned-tab.svg");

    // Browser favicons (16, 32, 48 PNG + multi-resolution favicon.ico)
    let fav_16 = render_svg_png(&favicon_svg, 16);
    let fav_32 = render_svg_png(&favicon_svg, 32);
    let fav_48 = render_svg_png(&favicon_svg, 48);
    fs::write(icons_dir.join("favicon-16x16.png"), &fav_16).expect("write favicon-16x16.png");
    fs::write(icons_dir.join("favicon-32x32.png"), &fav_32).expect("write favicon-32x32.png");
    fs::write(icons_dir.join("favicon-48x48.png"), &fav_48).expect("write favicon-48x48.png");
    let ico = build_ico(&[(16, &fav_16), (32, &fav_32), (48, &fav_48)]);
    fs::write(web_dir.join("favicon.ico"), ico).expect("write web/favicon.ico");

    // iOS & iPadOS opaque full-bleed Apple Touch Icons (120, 152, 167, 180 + root fallback)
    for size in [120u32, 152, 167, 180] {
        let png = render_svg_png(&apple_svg, size);
        fs::write(
            icons_dir.join(format!("apple-touch-icon-{size}x{size}.png")),
            &png,
        )
        .expect("write sized apple-touch-icon");
        if size == 180 {
            fs::write(icons_dir.join("apple-touch-icon.png"), &png)
                .expect("write web/icons/apple-touch-icon.png");
            fs::write(web_dir.join("apple-touch-icon.png"), &png)
                .expect("write root web/apple-touch-icon.png");
        }
    }

    // Android, Chrome & Desktop PWA icons ("purpose": "any")
    for size in [72u32, 96, 128, 144, 192, 256, 384, 512] {
        let png = render_svg_png(&logo_svg, size);
        fs::write(icons_dir.join(format!("icon-{size}.png")), png)
            .expect("write standard PWA icon");
    }

    // Android Adaptive / Maskable PWA icons ("purpose": "maskable", 80% W3C safe circle)
    for size in [192u32, 512] {
        let png = render_svg_png(&maskable_svg, size);
        fs::write(icons_dir.join(format!("icon-maskable-{size}.png")), png)
            .expect("write maskable PWA icon");
    }

    // Windows tile + OpenGraph social preview card (1200x630)
    let mstile_150 = render_svg_png(&apple_svg, 150);
    fs::write(icons_dir.join("mstile-150x150.png"), mstile_150).expect("write mstile-150x150.png");

    let og_card = render_svg_png_rect(&og_svg, 1200, 630);
    fs::write(icons_dir.join("og-card.png"), og_card).expect("write og-card.png");

    println!(
        "Generated complete JazzBell v0.0.2 icon suite in {}",
        web_dir.display()
    );
}
