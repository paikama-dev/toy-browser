//! Save a rendered frame as a PNG file.
//!
//! The `--screenshot <path>` option uses this module. It renders one frame
//! without a window, so no screen recording permission is necessary.
//!
//! ```text
//! Canvas (0x00RRGGBB u32 per pixel) -> R, G, B bytes -> png::Encoder -> file.png
//! ```
//!
//! PNG encoding. A PNG file starts with an 8-byte signature. Then it has "chunks": each
//! chunk is a length, a 4-letter type, the data, and a CRC checksum. `IHDR` gives the
//! width, the height, and the pixel format. `IDAT` holds the pixel rows, compressed with
//! zlib (deflate). `IEND` ends the file. PNG compression is lossless: the decoded pixels
//! are the same as the canvas pixels. The `png` crate writes all chunks.

use std::fs::File;
use std::io::BufWriter;

use crate::canvas::Canvas;

/// Writes the canvas to `path` as an 8-bit RGB PNG file.
/// Returns `Err` if the file cannot be created or written.
pub fn save_png(canvas: &Canvas, path: &str) -> Result<(), String> {
    let file = File::create(path).map_err(|e| format!("cannot create {path}: {e}"))?;
    // `BufWriter` collects small writes into large ones, so there are fewer system calls.
    let mut encoder = png::Encoder::new(
        BufWriter::new(file),
        canvas.width as u32,
        canvas.height as u32,
    );
    // Rgb and Eight: three channels, 8 bits each. The canvas has no alpha, so the file
    // has no alpha channel.
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);

    // Each canvas pixel is 0x00RRGGBB. PNG RGB wants three bytes per pixel: R, G, B.
    // `>> 16` moves red to the low byte, and `as u8` keeps only the low byte.
    let bytes: Vec<u8> = canvas
        .pixels
        .iter()
        .flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8])
        .collect();

    // `write_header` writes the signature and the `IHDR` chunk. `write_image_data`
    // compresses the rows into `IDAT`. The writer adds `IEND` when it is dropped.
    let mut writer = encoder
        .write_header()
        .map_err(|e| format!("cannot write PNG header: {e}"))?;
    writer
        .write_image_data(&bytes)
        .map_err(|e| format!("cannot write PNG data: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // `save_png` writes a file with a valid PNG signature and the correct size in `IHDR`.
    #[test]
    fn writes_a_png_file() {
        let mut canvas = Canvas::new(3, 2);
        canvas.pixels[0] = 0x00FF_0000;
        // The process id makes the file name unique, so two test runs do not collide.
        let path = std::env::temp_dir().join(format!("toy-browser-{}.png", std::process::id()));
        let path = path.to_str().unwrap();
        save_png(&canvas, path).unwrap();

        let bytes = std::fs::read(path).unwrap();
        std::fs::remove_file(path).unwrap();
        // Every PNG file starts with these 8 bytes.
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        // The IHDR chunk follows: length (13), "IHDR", width, height.
        // Width and height are 4-byte big-endian numbers: 3 and 2.
        assert_eq!(&bytes[12..16], b"IHDR");
        assert_eq!(&bytes[16..24], &[0, 0, 0, 3, 0, 0, 0, 2]);
    }
}
