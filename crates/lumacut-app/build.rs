//! Embeds the application icon and version information into lumacut.exe
//! (shown by Explorer, shortcuts, the taskbar and "Apps & features").

#[allow(dead_code)]
mod icon_art {
    include!("src/icon_art.rs");
}

fn main() {
    println!("cargo:rerun-if-changed=src/icon_art.rs");
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(windows)]
    {
        let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
        let ico_path = out.join("lumacut.ico");
        std::fs::write(&ico_path, build_ico(&[16, 20, 24, 32, 40, 48, 64, 128, 256])).expect("write icon");

        let version = std::env::var("CARGO_PKG_VERSION").unwrap();
        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico_path.to_str().unwrap())
            .set("ProductName", "Lumacut")
            .set("FileDescription", "Lumacut video editor")
            .set("CompanyName", "Lumacut")
            .set("LegalCopyright", "MIT License")
            .set("OriginalFilename", "lumacut.exe")
            .set("ProductVersion", &version)
            .set("FileVersion", &version);
        if let Err(e) = res.compile() {
            // A missing resource compiler must not break the build; the exe
            // just won't carry an icon.
            println!("cargo:warning=could not embed Windows resources: {e}");
        }
    }
}

/// Multi-resolution .ico with 32-bit BMP images (alpha + empty AND mask).
#[cfg(windows)]
fn build_ico(sizes: &[u32]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes.iter().map(|&n| bmp_entry(n, &icon_art::icon_rgba(n))).collect();
    let mut ico = Vec::new();
    ico.extend_from_slice(&[0, 0, 1, 0]);
    ico.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (n, img) in sizes.iter().zip(&images) {
        let dim = if *n >= 256 { 0 } else { *n as u8 };
        ico.extend_from_slice(&[dim, dim, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes()); // planes
        ico.extend_from_slice(&32u16.to_le_bytes()); // bpp
        ico.extend_from_slice(&(img.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in images {
        ico.extend_from_slice(&img);
    }
    ico
}

#[cfg(windows)]
fn bmp_entry(n: u32, rgba: &[u8]) -> Vec<u8> {
    let mask_row = n.div_ceil(32) * 4;
    let mut v = Vec::new();
    v.extend_from_slice(&40u32.to_le_bytes());
    v.extend_from_slice(&(n as i32).to_le_bytes());
    v.extend_from_slice(&((n * 2) as i32).to_le_bytes()); // XOR + AND heights
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&32u16.to_le_bytes());
    v.extend_from_slice(&[0u8; 24]); // compression, sizes, resolution, palette
    for y in (0..n).rev() {
        for x in 0..n {
            let i = ((y * n + x) * 4) as usize;
            v.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    v.extend(std::iter::repeat_n(0u8, (mask_row * n) as usize));
    v
}
