use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

#[derive(Clone, Copy)]
struct Rgba(f32, f32, f32, f32);

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = clamp01((x - edge0) / (edge1 - edge0));
    t * t * (3.0 - 2.0 * t)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn blend_over(dst: Rgba, src: Rgba) -> Rgba {
    let sa = clamp01(src.3);
    let da = clamp01(dst.3);
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-6 {
        return Rgba(0.0, 0.0, 0.0, 0.0);
    }
    Rgba(
        (src.0 * sa + dst.0 * da * (1.0 - sa)) / out_a,
        (src.1 * sa + dst.1 * da * (1.0 - sa)) / out_a,
        (src.2 * sa + dst.2 * da * (1.0 - sa)) / out_a,
        out_a,
    )
}

fn sd_rounded_box(px: f32, py: f32, bx: f32, by: f32, r: f32) -> f32 {
    let qx = px.abs() - bx + r;
    let qy = py.abs() - by + r;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

fn sd_diamond_star(x: f32, y: f32, outer: f32, waist: f32) -> f32 {
    // Smooth 4-point faceted compass star via superellipse / concave kite
    let ax = x.abs();
    let ay = y.abs();
    let d1 = (ax / outer + ay / waist) - 1.0;
    let d2 = (ay / outer + ax / waist) - 1.0;
    let d = d1.min(d2);
    d * (waist * 0.65)
}

fn sample_pixel(u: f32, v: f32, px_size: f32) -> [u8; 4] {
    // Coordinates normalized to [-1, 1]
    let x = u * 2.0 - 1.0;
    let y = v * 2.0 - 1.0;
    let aa = (2.0 / px_size) * 1.05;

    // 1. Midnight Sapphire squircle корпус
    let d_bg = sd_rounded_box(x, y, 0.88, 0.88, 0.38);
    let bg_mask = 1.0 - smoothstep(-aa, aa, d_bg);
    if bg_mask <= 0.001 {
        return [0, 0, 0, 0];
    }

    let grad_y = clamp01((y + 0.88) / 1.76);
    let light_dist = ((x + 0.38).powi(2) + (y + 0.45).powi(2)).sqrt();
    let studio_glow = (1.0 - smoothstep(0.0, 1.45, light_dist)) * 0.45;

    // Deep obsidian sapphire palette (#060A14 -> #0F1A30 + top-left lift)
    let mut col = Rgba(
        lerp(8.0 / 255.0, 15.0 / 255.0, grad_y) + studio_glow * 0.06,
        lerp(13.0 / 255.0, 26.0 / 255.0, grad_y) + studio_glow * 0.11,
        lerp(24.0 / 255.0, 48.0 / 255.0, grad_y) + studio_glow * 0.22,
        bg_mask,
    );

    // Subtle glass specular rim on outer bevel
    let rim_band = (1.0 - smoothstep(0.0, aa * 2.1, d_bg.abs())) * bg_mask;
    let rim_top = clamp01(0.55 - y * 0.42);
    col = blend_over(
        col,
        Rgba(125.0 / 255.0, 185.0 / 255.0, 255.0 / 255.0, rim_band * rim_top * 0.55),
    );

    // Soft aurora ambient bloom behind the compass
    let r = (x * x + y * y).sqrt();
    let ambient = (1.0 - smoothstep(0.10, 0.78, r)) * 0.26 * bg_mask;
    col = blend_over(col, Rgba(37.0 / 255.0, 99.0 / 255.0, 235.0 / 255.0, ambient));

    // 2. Sweeping Tapered Aurora Orbital Ring (angle-modulated aperture)
    let ang = y.atan2(x); // -pi..pi
    // Rotate cut gap to top-right (~ -pi/4)
    let mut rel = ang + std::f32::consts::FRAC_PI_4;
    if rel > std::f32::consts::PI {
        rel -= 2.0 * std::f32::consts::PI;
    }
    let gap_mask = smoothstep(0.28, 0.62, rel.abs());
    let ring_thickness = lerp(0.036, 0.088, clamp01((rel.abs() - 0.3) / 2.6));
    let d_ring = (r - 0.53).abs() - ring_thickness;
    let ring_alpha = (1.0 - smoothstep(-aa, aa, d_ring)) * gap_mask * bg_mask;
    if ring_alpha > 0.001 {
        let arc_t = clamp01((x + 0.55) / 1.1);
        let top_t = clamp01((-y + 0.55) / 1.1);
        let ring_col = Rgba(
            lerp(37.0 / 255.0, 94.0 / 255.0, arc_t * 0.6 + top_t * 0.4),
            lerp(99.0 / 255.0, 234.0 / 255.0, arc_t * 0.5 + top_t * 0.5),
            lerp(235.0 / 255.0, 248.0 / 255.0, 0.7),
            ring_alpha * 0.96,
        );
        col = blend_over(col, ring_col);
    }

    // 3. Faceted 4-Point Compass Star Needle tilted +18 deg in optical center
    let rot: f32 = -0.314; // -18 deg visual right-up tilt
    let (s, c) = rot.sin_cos();
    let rx = x * c - y * s;
    let ry = x * s + y * c;
    let d_star = sd_diamond_star(rx, ry, 0.44, 0.14);
    let star_alpha = (1.0 - smoothstep(-aa, aa, d_star)) * bg_mask;
    if star_alpha > 0.001 {
        // Split-facet shading (left/top bright white-ice, right/bottom cool cyan)
        let facet = if rx + ry * 0.35 < 0.0 { 1.0 } else { 0.0 };
        let star_col = if facet > 0.5 {
            Rgba(248.0 / 255.0, 251.0 / 255.0, 1.0, star_alpha)
        } else {
            Rgba(147.0 / 255.0, 212.0 / 255.0, 254.0 / 255.0, star_alpha)
        };
        col = blend_over(col, star_col);
    }

    // Precision sapphire jewel core dot at compass pivot
    let d_pivot = r - 0.068;
    let pivot_alpha = (1.0 - smoothstep(-aa, aa, d_pivot)) * bg_mask;
    if pivot_alpha > 0.001 {
        col = blend_over(col, Rgba(15.0 / 255.0, 23.0 / 255.0, 42.0 / 255.0, pivot_alpha));
    }
    let d_spark = r - 0.036;
    let spark_alpha = (1.0 - smoothstep(-aa, aa, d_spark)) * bg_mask;
    if spark_alpha > 0.001 {
        col = blend_over(col, Rgba(52.0 / 255.0, 211.0 / 255.0, 153.0 / 255.0, spark_alpha));
    }

    [
        (clamp01(col.0) * 255.0).round() as u8,
        (clamp01(col.1) * 255.0).round() as u8,
        (clamp01(col.2) * 255.0).round() as u8,
        (clamp01(col.3) * 255.0).round() as u8,
    ]
}

fn render_rgba(size: u32) -> Vec<u8> {
    let mut buf = Vec::with_capacity((size * size * 4) as usize);
    let f = size as f32;
    let ss: u32 = if size <= 64 { 4 } else { 2 };
    let inv_ss = 1.0 / (ss as f32);
    let samples = ss * ss;
    for py in 0..size {
        for px in 0..size {
            let mut acc = [0u32; 4];
            for sy in 0..ss {
                for sx in 0..ss {
                    let u = (px as f32 + (sx as f32 + 0.5) * inv_ss) / f;
                    let v = (py as f32 + (sy as f32 + 0.5) * inv_ss) / f;
                    let p = sample_pixel(u, v, f);
                    acc[0] += p[0] as u32;
                    acc[1] += p[1] as u32;
                    acc[2] += p[2] as u32;
                    acc[3] += p[3] as u32;
                }
            }
            buf.push((acc[0] / samples) as u8);
            buf.push((acc[1] / samples) as u8);
            buf.push((acc[2] / samples) as u8);
            buf.push((acc[3] / samples) as u8);
        }
    }
    buf
}

fn build_dib_entry(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mut dib = Vec::new();
    // BITMAPINFOHEADER (40 bytes)
    dib.extend_from_slice(&40u32.to_le_bytes()); // biSize
    dib.extend_from_slice(&(size as i32).to_le_bytes()); // biWidth
    dib.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // biHeight (XOR + AND)
    dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    dib.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    dib.extend_from_slice(&0u32.to_le_bytes()); // biCompression (BI_RGB)
    let xor_size = size * size * 4;
    let and_stride = ((size + 31) / 32) * 4;
    let and_size = and_stride * size;
    dib.extend_from_slice(&(xor_size + and_size).to_le_bytes()); // biSizeImage
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());

    // Bottom-up BGRA pixels
    for y in (0..size).rev() {
        for x in 0..size {
            let idx = ((y * size + x) * 4) as usize;
            dib.push(rgba[idx + 2]);
            dib.push(rgba[idx + 1]);
            dib.push(rgba[idx]);
            dib.push(rgba[idx + 3]);
        }
    }

    // Bottom-up 1bpp AND mask (0 = use alpha channel, 1 = transparent)
    for y in (0..size).rev() {
        let mut row = vec![0u8; and_stride as usize];
        for x in 0..size {
            let idx = ((y * size + x) * 4) as usize;
            if rgba[idx + 3] == 0 {
                row[(x / 8) as usize] |= 1 << (7 - (x % 8));
            }
        }
        dib.extend_from_slice(&row);
    }
    dib
}

fn build_multi_ico(sizes: &[u32]) -> Vec<u8> {
    let count = sizes.len() as u16;
    let mut entries: Vec<(u32, Vec<u8>)> = Vec::with_capacity(sizes.len());
    for &sz in sizes {
        let rgba = render_rgba(sz);
        entries.push((sz, build_dib_entry(sz, &rgba)));
    }

    let mut out = Vec::new();
    // ICONDIR header (6 bytes)
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type: 1 = ICO
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = 6u32 + (sizes.len() as u32) * 16u32;
    for (sz, dib) in &entries {
        let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
        out.push(dim); // width
        out.push(dim); // height
        out.push(0); // color count
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bit count
        out.extend_from_slice(&(dib.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += dib.len() as u32;
    }

    for (_, dib) in entries {
        out.extend_from_slice(&dib);
    }
    out
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i + 3 <= input.len() {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8) | (input[i + 2] as u32);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push(TABLE[(n & 63) as usize] as char);
        i += 3;
    }
    let rem = input.len() - i;
    if rem == 1 {
        let n = (input[i] as u32) << 16;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rem == 2 {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push('=');
    }
    out
}

fn build_embedded_font_artifacts(fonts_dir: &std::path::Path) -> (String, String, String) {
    let manifest_path = fonts_dir.join("fonts.json");
    let Ok(raw) = fs::read_to_string(&manifest_path) else {
        let empty_tbl = "fn lookup_embedded_font_woff2(_name: &str) -> Option<&'static [u8]> { None }\n".to_string();
        return (String::new(), String::new(), empty_tbl);
    };
    let mut embedded_css = String::with_capacity(200_000);
    let mut http_css = String::with_capacity(2048);
    let mut table_rs = String::from("fn lookup_embedded_font_woff2(name: &str) -> Option<&'static [u8]> {\n    match name {\n");
    for obj in raw.split('{').skip(1) {
        let body = obj.split('}').next().unwrap_or("");
        let extract_str = |key: &str| -> Option<String> {
            let needle = format!("\"{key}\"");
            let pos = body.find(&needle)?;
            let rest = &body[pos + needle.len()..];
            let colon = rest.find(':')?;
            let after = rest[colon + 1..].trim_start();
            let after_q = after.strip_prefix('"')?;
            let end_q = after_q.find('"')?;
            Some(after_q[..end_q].to_string())
        };
        let extract_num = |key: &str| -> Option<u32> {
            let needle = format!("\"{key}\"");
            let pos = body.find(&needle)?;
            let rest = &body[pos + needle.len()..];
            let colon = rest.find(':')?;
            let digits: String = rest[colon + 1..]
                .trim_start()
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            digits.parse::<u32>().ok()
        };
        let (Some(weight), Some(fname), Some(range)) = (
            extract_num("weight"),
            extract_str("file"),
            extract_str("unicode_range"),
        ) else {
            continue;
        };
        let woff_path = fonts_dir.join(&fname);
        println!("cargo:rerun-if-changed={}", woff_path.display());
        let Ok(bytes) = fs::read(&woff_path) else {
            continue;
        };
        let b64 = base64_encode(&bytes);
        embedded_css.push_str(&format!(
            "@font-face{{font-family:'Be Vietnam Pro';font-style:normal;font-weight:{weight};font-display:block;src:url(data:font/woff2;base64,{b64}) format('woff2');unicode-range:{range};}}\n"
        ));
        http_css.push_str(&format!(
            "@font-face{{font-family:'Be Vietnam Pro';font-style:normal;font-weight:{weight};font-display:block;src:url('/assets/fonts/{fname}') format('woff2');unicode-range:{range};}}\n"
        ));
        let slash_path = woff_path.to_string_lossy().replace('\\', "/");
        table_rs.push_str(&format!(
            "        \"{fname}\" => Some(include_bytes!(\"{slash_path}\")),\n"
        ));
    }
    table_rs.push_str("        _ => None,\n    }\n}\n");
    (embedded_css, http_css, table_rs)
}

fn crc32_png(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn adler32_zlib(data: &[u8]) -> u32 {
    let mut s1: u32 = 1;
    let mut s2: u32 = 0;
    for &b in data {
        s1 = (s1 + b as u32) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}

fn push_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32_png(&out[crc_start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn encode_rgba_png_uncompressed(size: u32, rgba: &[u8]) -> Vec<u8> {
    let row_bytes = (size * 4) as usize;
    let mut raw = Vec::with_capacity((size as usize) * (1 + row_bytes));
    for y in 0..(size as usize) {
        raw.push(0); // PNG filter: None
        let start = y * row_bytes;
        raw.extend_from_slice(&rgba[start..start + row_bytes]);
    }
    let mut zlib = Vec::with_capacity(raw.len() + 64);
    zlib.extend_from_slice(&[0x78, 0x01]); // zlib header (no compression / fastest)
    let chunks: Vec<&[u8]> = raw.chunks(32768).collect();
    for (idx, ch) in chunks.iter().enumerate() {
        let is_last = idx + 1 == chunks.len();
        zlib.push(if is_last { 0x01 } else { 0x00 });
        let len = ch.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(ch);
    }
    zlib.extend_from_slice(&adler32_zlib(&raw).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    push_png_chunk(&mut png, b"IHDR", &ihdr);
    push_png_chunk(&mut png, b"IDAT", &zlib);
    push_png_chunk(&mut png, b"IEND", &[]);
    png
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/fonts/fonts.json");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR missing"));

    let (embedded_fonts, http_fonts, http_fonts_table) =
        build_embedded_font_artifacts(&manifest_dir.join("assets").join("fonts"));
    fs::write(out_dir.join("embedded_fonts.css"), &embedded_fonts)
        .expect("write embedded_fonts.css");
    fs::write(out_dir.join("http_fonts.css"), &http_fonts)
        .expect("write http_fonts.css");
    fs::write(out_dir.join("http_fonts_table.rs"), &http_fonts_table)
        .expect("write http_fonts_table.rs");

    let icon_rgba_32 = render_rgba(32);
    fs::write(out_dir.join("icon_32_rgba.bin"), &icon_rgba_32).expect("write icon_32_rgba.bin");

    let icon_rgba_128 = render_rgba(128);
    let icon_png_128 = encode_rgba_png_uncompressed(128, &icon_rgba_128);
    let icon_data_uri = format!("data:image/png;base64,{}", base64_encode(&icon_png_128));
    fs::write(out_dir.join("setup_icon_uri.txt"), &icon_data_uri)
        .expect("write setup_icon_uri.txt");

    let ico_bytes = build_multi_ico(&[16, 32, 48, 64, 256]);
    let out_ico = out_dir.join("nano-browse.ico");
    fs::write(&out_ico, &ico_bytes).expect("write OUT_DIR ico");

    let assets_dir = manifest_dir.join("assets");
    let _ = fs::create_dir_all(&assets_dir);
    let _ = fs::write(assets_dir.join("nano-browse.ico"), &ico_bytes);

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" {
        let pkg_ver = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_string());
        let mut ver_parts = pkg_ver
            .split('.')
            .map(|s| s.parse::<u16>().unwrap_or(0));
        let v_maj = ver_parts.next().unwrap_or(0);
        let v_min = ver_parts.next().unwrap_or(1);
        let v_pat = ver_parts.next().unwrap_or(0);
        let ver_str = format!("{v_maj}.{v_min}.{v_pat}.0");

        let ico_slash = out_ico.to_string_lossy().replace('\\', "/");
        let rc_path = out_dir.join("app.rc");
        let obj_path = out_dir.join("app_icon.o");
        let rc_content = format!(
            "1 ICON \"{ico_slash}\"\n\
1 VERSIONINFO\n\
FILEVERSION {v_maj},{v_min},{v_pat},0\n\
PRODUCTVERSION {v_maj},{v_min},{v_pat},0\n\
FILEFLAGSMASK 0x3fL\n\
FILEFLAGS 0x0L\n\
FILEOS 0x40004L\n\
FILETYPE 0x1L\n\
FILESUBTYPE 0x0L\n\
BEGIN\n\
  BLOCK \"StringFileInfo\"\n\
  BEGIN\n\
    BLOCK \"040904B0\"\n\
    BEGIN\n\
      VALUE \"CompanyName\", \"NanoBrowse\\0\"\n\
      VALUE \"FileDescription\", \"NanoBrowse Web Browser\\0\"\n\
      VALUE \"FileVersion\", \"{ver_str}\\0\"\n\
      VALUE \"InternalName\", \"nano-browse.exe\\0\"\n\
      VALUE \"LegalCopyright\", \"Copyright (c) 2026 NanoBrowse\\0\"\n\
      VALUE \"OriginalFilename\", \"nano-browse.exe\\0\"\n\
      VALUE \"ProductName\", \"NanoBrowse\\0\"\n\
      VALUE \"ProductVersion\", \"{ver_str}\\0\"\n\
    END\n\
  END\n\
  BLOCK \"VarFileInfo\"\n\
  BEGIN\n\
    VALUE \"Translation\", 0x0409, 1200\n\
  END\n\
END\n"
        );
        fs::write(&rc_path, rc_content).expect("write app.rc");

        let status = Command::new("windres")
            .arg("-i")
            .arg(&rc_path)
            .arg("-o")
            .arg(&obj_path)
            .arg("-O")
            .arg("coff")
            .status();

        match status {
            Ok(s) if s.success() && obj_path.exists() => {
                println!("cargo:rustc-link-arg-bins={}", obj_path.display());
            }
            Ok(s) => {
                println!("cargo:warning=windres exited with {s}; skipping PE icon resource");
            }
            Err(e) => {
                println!("cargo:warning=windres not available ({e}); skipping PE icon resource");
            }
        }
    }
}
