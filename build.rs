use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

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

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/fonts/fonts.json");
    println!("cargo:rerun-if-changed=assets/nano-browse.svg");
    println!("cargo:rerun-if-changed=assets/nano-browse.ico");
    println!("cargo:rerun-if-changed=assets/icon_32_rgba.bin");
    println!("cargo:rerun-if-changed=assets/icon_64_rgba.bin");
    println!("cargo:rerun-if-changed=assets/icon_128.png");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR missing"));
    let assets_dir = manifest_dir.join("assets");

    let (embedded_fonts, http_fonts, http_fonts_table) =
        build_embedded_font_artifacts(&assets_dir.join("fonts"));
    fs::write(out_dir.join("embedded_fonts.css"), &embedded_fonts)
        .expect("write embedded_fonts.css");
    fs::write(out_dir.join("http_fonts.css"), &http_fonts)
        .expect("write http_fonts.css");
    fs::write(out_dir.join("http_fonts_table.rs"), &http_fonts_table)
        .expect("write http_fonts_table.rs");

    // Frameless Solar Flame Curl (#12) pre-baked icon assets
    let icon_rgba_32 = fs::read(assets_dir.join("icon_32_rgba.bin"))
        .expect("read assets/icon_32_rgba.bin");
    assert_eq!(icon_rgba_32.len(), 32 * 32 * 4, "icon_32_rgba.bin must be 32x32 RGBA (4096 bytes)");
    fs::write(out_dir.join("icon_32_rgba.bin"), &icon_rgba_32)
        .expect("write OUT_DIR/icon_32_rgba.bin");

    let icon_rgba_64 = fs::read(assets_dir.join("icon_64_rgba.bin"))
        .expect("read assets/icon_64_rgba.bin");
    assert_eq!(icon_rgba_64.len(), 64 * 64 * 4, "icon_64_rgba.bin must be 64x64 RGBA (16384 bytes)");
    fs::write(out_dir.join("icon_64_rgba.bin"), &icon_rgba_64)
        .expect("write OUT_DIR/icon_64_rgba.bin");

    let icon_png_128 = fs::read(assets_dir.join("icon_128.png"))
        .expect("read assets/icon_128.png");
    let icon_data_uri = format!("data:image/png;base64,{}", base64_encode(&icon_png_128));
    fs::write(out_dir.join("setup_icon_uri.txt"), &icon_data_uri)
        .expect("write OUT_DIR/setup_icon_uri.txt");

    let ico_bytes = fs::read(assets_dir.join("nano-browse.ico"))
        .expect("read assets/nano-browse.ico");
    let out_ico = out_dir.join("nano-browse.ico");
    fs::write(&out_ico, &ico_bytes).expect("write OUT_DIR/nano-browse.ico");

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
