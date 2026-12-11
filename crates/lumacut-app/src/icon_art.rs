// Lumacut logo, drawn procedurally (no image assets in the repo).
// Shared by the window icon (theme.rs) and the .exe icon (build.rs via include!).

/// RGBA pixels of the logo at `n`×`n`, 4×4 supersampled for smooth edges.
pub fn icon_rgba(n: u32) -> Vec<u8> {
    const SS: u32 = 4;
    let mut rgba = vec![0u8; (n * n * 4) as usize];
    for y in 0..n {
        for x in 0..n {
            let (mut teal, mut white) = (0u32, 0u32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let fx = (x as f32 + (sx as f32 + 0.5) / SS as f32) / n as f32;
                    let fy = (y as f32 + (sy as f32 + 0.5) / SS as f32) / n as f32;
                    // Rounded square.
                    let cx = fx.clamp(0.18, 0.82);
                    let cy = fy.clamp(0.18, 0.82);
                    if ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt() >= 0.16 {
                        continue;
                    }
                    // Play triangle.
                    if fx > 0.36 && fx < 0.74 && (fy - 0.5).abs() < (0.74 - fx) * 0.62 {
                        white += 1;
                    } else {
                        teal += 1;
                    }
                }
            }
            let cov = teal + white;
            if cov == 0 {
                continue;
            }
            let mix = |t: u32, w: u32| ((t * teal + w * white) / cov) as u8;
            let i = ((y * n + x) * 4) as usize;
            rgba[i] = mix(0x1f, 255);
            rgba[i + 1] = mix(0xb8, 255);
            rgba[i + 2] = mix(0xc4, 255);
            rgba[i + 3] = (cov * 255 / (SS * SS)) as u8;
        }
    }
    rgba
}
