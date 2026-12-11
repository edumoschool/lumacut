//! Write the Lumacut logo as a PNG (used for the Claude Desktop extension).
//! cargo run -p lumacut-app --example icon_png -- out.png [size]
mod icon_art {
    include!("../src/icon_art.rs");
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("usage: icon_png <out.png> [size]");
    let n: u32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(256);
    let rgba = icon_art::icon_rgba(n);
    let png = lumacut_media::ffmpeg::encode_png(n, n, &rgba).expect("FFmpeg is needed to encode the PNG");
    std::fs::write(&out, png).expect("write png");
}
