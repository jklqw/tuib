use std::env;

use image::imageops::FilterType;

use crate::error::CoreError;

/// Maximum per-image download size (2 MiB) when inline images are enabled.
pub const MAX_INLINE_IMAGE_BYTES: usize = 2 * 1024 * 1024;
/// Maximum number of inline images fetched automatically per page load.
pub const MAX_INLINE_IMAGES_PER_PAGE: usize = 8;
/// Default thumbnail bounding box in pixels (96x64 => up to 96x32 terminal half-block cells).
pub const DEFAULT_IMAGE_MAX_WIDTH: u32 = 96;
pub const DEFAULT_IMAGE_MAX_HEIGHT: u32 = 64;

/// Render-agnostic downscaled RGB24 pixel buffer stored on [`crate::Block::Image`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImagePixels {
    pub width: u32,
    pub height: u32,
    /// Packed row-major RGB bytes (`width * height * 3`).
    pub rgb: Vec<u8>,
}

impl ImagePixels {
    pub fn pixel(&self, x: u32, y: u32) -> (u8, u8, u8) {
        let idx = ((y * self.width + x) * 3) as usize;
        if idx + 2 < self.rgb.len() {
            (self.rgb[idx], self.rgb[idx + 1], self.rgb[idx + 2])
        } else {
            (0, 0, 0)
        }
    }
}

/// Terminal graphics protocol preference for inline image rendering and preview export.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ImageProtocol {
    #[default]
    Auto,
    HalfBlock,
    Kitty,
    Sixel,
}

impl ImageProtocol {
    pub fn from_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "halfblock" | "half-block" | "unicode" | "blocks" => Some(Self::HalfBlock),
            "kitty" => Some(Self::Kitty),
            "sixel" => Some(Self::Sixel),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::HalfBlock => "halfblock",
            Self::Kitty => "kitty",
            Self::Sixel => "sixel",
        }
    }

    /// Resolves `Auto` against the current terminal's environment variables.
    pub fn resolve(self) -> Self {
        match self {
            Self::Auto => detect_terminal_image_protocol(),
            other => other,
        }
    }
}

/// Detects whether the current terminal supports Kitty graphics, Sixel, or Unicode half-blocks.
pub fn detect_terminal_image_protocol() -> ImageProtocol {
    if env::var_os("KITTY_WINDOW_ID").is_some() {
        return ImageProtocol::Kitty;
    }
    let term_prog = env::var("TERM_PROGRAM")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let term = env::var("TERM").unwrap_or_default().to_ascii_lowercase();

    if term.contains("kitty") || term_prog.contains("wezterm") || term_prog.contains("ghostty") {
        return ImageProtocol::Kitty;
    }
    if term.contains("sixel")
        || term.contains("mlterm")
        || term.contains("foot")
        || term_prog.contains("mintty")
    {
        return ImageProtocol::Sixel;
    }
    ImageProtocol::HalfBlock
}

/// Decodes PNG, JPEG, GIF, or WebP bytes and resizes them proportionally into `max_width x max_height`.
pub fn decode_image_bytes(
    bytes: &[u8],
    max_width: u32,
    max_height: u32,
) -> Result<ImagePixels, CoreError> {
    if bytes.is_empty() {
        return Err(CoreError::Http("image payload is empty".to_string()));
    }
    let img = image::load_from_memory(bytes)
        .map_err(|e| CoreError::Http(format!("image decode failed: {e}")))?;

    let w = max_width.max(2);
    let h = max_height.max(2);
    let resized = if img.width() > w || img.height() > h {
        img.resize(w, h, FilterType::Triangle)
    } else {
        img
    };
    let rgb_img = resized.to_rgb8();
    Ok(ImagePixels {
        width: rgb_img.width(),
        height: rgb_img.height(),
        rgb: rgb_img.into_raw(),
    })
}

/// Encodes [`ImagePixels`] into a chunked Kitty Graphics Protocol APC sequence (`f=24`, RGB24).
pub fn encode_kitty_rgb(pixels: &ImagePixels, cols: u16, rows: u16) -> String {
    let encoded = base64_encode(&pixels.rgb);
    let chunks: Vec<&str> = encoded
        .as_bytes()
        .chunks(4096)
        .map(|c| std::str::from_utf8(c).unwrap_or(""))
        .collect();

    let mut out = String::with_capacity(encoded.len() + chunks.len() * 32);
    for (idx, chunk) in chunks.iter().enumerate() {
        let more = u8::from(idx + 1 < chunks.len());
        if idx == 0 {
            out.push_str(&format!(
                "\x1b_Ga=T,f=24,s={},v={},c={},r={},q=2,m={more};{chunk}\x1b\\",
                pixels.width, pixels.height, cols, rows
            ));
        } else {
            out.push_str(&format!("\x1b_Gm={more};{chunk}\x1b\\"));
        }
    }
    out
}

/// Encodes [`ImagePixels`] into a DCS Sixel stream using a compact 6x6x6 RGB web-safe palette.
pub fn encode_sixel_rgb(pixels: &ImagePixels) -> String {
    let mut out = String::with_capacity(pixels.rgb.len() + 256);
    out.push_str("\x1bPq");
    out.push_str(&format!("\"1;1;{};{}", pixels.width, pixels.height));

    let mut used_palette = [false; 216];
    let mut indexed = vec![0u8; (pixels.width * pixels.height) as usize];
    for y in 0..pixels.height {
        for x in 0..pixels.width {
            let (r, g, b) = pixels.pixel(x, y);
            let ri = ((r as u16 * 5) / 255) as u8;
            let gi = ((g as u16 * 5) / 255) as u8;
            let bi = ((b as u16 * 5) / 255) as u8;
            let reg = ri * 36 + gi * 6 + bi;
            used_palette[reg as usize] = true;
            indexed[(y * pixels.width + x) as usize] = reg;
        }
    }

    for (reg, &used) in used_palette.iter().enumerate() {
        if !used {
            continue;
        }
        let r = (reg / 36) * 20;
        let g = ((reg / 6) % 6) * 20;
        let b = (reg % 6) * 20;
        out.push_str(&format!("#{reg};2;{r};{g};{b}"));
    }

    let w = pixels.width as usize;
    let h = pixels.height as usize;
    for band_y in (0..h).step_by(6) {
        let mut band_colors = [false; 216];
        for dy in 0..6 {
            let y = band_y + dy;
            if y >= h {
                break;
            }
            for x in 0..w {
                band_colors[indexed[y * w + x] as usize] = true;
            }
        }

        let mut first_in_band = true;
        for (reg, &present) in band_colors.iter().enumerate() {
            if !present {
                continue;
            }
            if !first_in_band {
                out.push('$');
            }
            first_in_band = false;
            out.push_str(&format!("#{reg}"));

            let mut run_ch = 0u8;
            let mut run_len = 0usize;
            for x in 0..w {
                let mut mask = 0u8;
                for dy in 0..6 {
                    let y = band_y + dy;
                    if y < h && indexed[y * w + x] as usize == reg {
                        mask |= 1 << dy;
                    }
                }
                let ch = 63 + mask;
                if ch == run_ch {
                    run_len += 1;
                } else {
                    flush_sixel_run(&mut out, run_ch, run_len);
                    run_ch = ch;
                    run_len = 1;
                }
            }
            flush_sixel_run(&mut out, run_ch, run_len);
        }
        out.push('-');
    }

    out.push_str("\x1b\\");
    out
}

fn flush_sixel_run(out: &mut String, ch: u8, count: usize) {
    if count == 0 {
        return;
    }
    let sym = ch as char;
    if count >= 4 {
        out.push_str(&format!("!{count}{sym}"));
    } else {
        for _ in 0..count {
            out.push(sym);
        }
    }
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use image::{ImageFormat, Rgb, RgbImage};

    use super::*;

    #[test]
    fn decodes_png_and_encodes_kitty_and_sixel_cleanly() {
        let mut img = RgbImage::new(4, 4);
        for y in 0..4 {
            for x in 0..4 {
                img.put_pixel(x, y, Rgb([255, 0, 128]));
            }
        }
        let mut buf = Cursor::new(Vec::new());
        img.write_to(&mut buf, ImageFormat::Png).unwrap();

        let decoded = decode_image_bytes(buf.get_ref(), 32, 32).unwrap();
        assert_eq!(decoded.width, 4);
        assert_eq!(decoded.height, 4);
        assert_eq!(decoded.pixel(0, 0), (255, 0, 128));

        let kitty = encode_kitty_rgb(&decoded, 4, 2);
        assert!(kitty.starts_with("\x1b_Ga=T,f=24,s=4,v=4,c=4,r=2,q=2,m=0;"));
        assert!(kitty.ends_with("\x1b\\"));

        let sixel = encode_sixel_rgb(&decoded);
        assert!(sixel.starts_with("\x1bPq\"1;1;4;4"));
        assert!(sixel.ends_with("\x1b\\"));
    }
}
