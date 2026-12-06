//! Decoded images.
//!
//! An image file (PNG, JPEG, GIF, WebP) is compressed. Before the browser can draw it,
//! it must decode the file into a grid of pixels. The `image` crate does the decoding.
//! We keep the pixels in the format that the canvas uses, plus an alpha channel.
//!
//! ```text
//! file bytes (PNG, JPEG, ...) -> image::load_from_memory -> RGBA bytes -> Image (0xAARRGGBB)
//! ```
//!
//! Image decoding. Each format stores pixels in its own compressed form. PNG uses
//! lossless compression. JPEG uses lossy compression: it drops detail that the eye does
//! not see well. The first bytes of a file (the "magic number") tell the format. The
//! decoder undoes the compression and gives one color for each pixel.
//!
//! RGBA. A decoded pixel has four channels: red, green, blue, and alpha, each 0 to 255.
//! Alpha is the opacity: 0 is fully transparent and 255 is fully opaque. A PNG logo can
//! have transparent corners, so the page background shows through them.
//!
//! One image pixel is one CSS pixel. On a Retina display the image is drawn two times
//! larger in device pixels, so it can look a little soft. Real browsers use `srcset` to
//! load a larger image for those displays.
//!
//! Real browsers also decode images on other threads, decode only the visible part of
//! large images, play animated GIFs, and read color profiles. This toy shows the first
//! frame of a GIF and ignores color profiles.

use std::fmt;

/// A decoded image: its size and one color for each pixel.
pub struct Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Row by row, from the top-left corner. Each pixel is `0xAARRGGBB`.
    /// The pixel at column `x` and row `y` is at index `y * width + x`.
    pub pixels: Vec<u32>,
}

impl Image {
    /// Decodes an image file. The `image` crate finds the format from the first bytes.
    /// Returns `Err` if the format is not known (for example SVG) or the data is damaged.
    pub fn decode(bytes: &[u8]) -> Result<Image, String> {
        let decoded = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
        // Formats store pixels in different layouts: gray, RGB, palette, 16-bit.
        // `to_rgba8` changes all of them into 4 bytes per pixel: R, G, B, A.
        let rgba = decoded.to_rgba8();
        // Pack the four bytes into one `u32`: alpha in the top byte, then red, green,
        // and blue. The low 24 bits are then the same as a canvas `Color`.
        let pixels = rgba
            .pixels()
            .map(|p| {
                let [r, g, b, a] = p.0;
                (u32::from(a) << 24) | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
            })
            .collect();
        Ok(Image {
            width: rgba.width(),
            height: rgba.height(),
            pixels,
        })
    }
}

/// Only the size, so that dumps and test messages stay short.
impl fmt::Debug for Image {
    /// Writes `Image(WxH)`, for example `Image(640x480)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Image({}x{})", self.width, self.height)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Encodes a small PNG file: `width` x `height`, red on the left half, half-transparent blue on the right.
    /// Other test modules use it to get image bytes with no file on disk.
    pub fn png_bytes(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        // Four bytes per pixel, row by row: R, G, B, A.
        let mut data = Vec::new();
        for _ in 0..height {
            for x in 0..width {
                if x < width / 2 {
                    data.extend([255, 0, 0, 255]);
                } else {
                    data.extend([0, 0, 255, 128]);
                }
            }
        }
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&data).unwrap();
        // Drop the writer to finish the file and to end its borrow of `bytes`.
        drop(writer);
        bytes
    }

    // A PNG decodes to the correct size, and RGBA bytes pack into 0xAARRGGBB.
    #[test]
    fn decodes_png() {
        let image = Image::decode(&png_bytes(4, 2)).unwrap();
        assert_eq!((image.width, image.height), (4, 2));
        assert_eq!(image.pixels[0], 0xFFFF_0000);
        assert_eq!(image.pixels[3], 0x8000_00FF);
    }

    // Data that is not a known image format is an error, not a panic.
    #[test]
    fn rejects_other_data() {
        assert!(Image::decode(b"<svg></svg>").is_err());
    }
}
