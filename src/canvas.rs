//! Drawing into pixels.
//!
//! The window shows a grid of pixels. Each pixel is one `u32` in the format
//! `0x00RRGGBB`. This module fills rectangles and draws text into that grid.
//! All later stages (layout, paint) end here.
//!
//! ```text
//! fill_rect / draw_text / draw_image   (positions in device pixels, as f32)
//!        -> Canvas.pixels               (width * height colors, row by row)
//! ```
//!
//! Pixel grid. The pixels are in one `Vec`, row by row from the top-left corner. The
//! pixel at column `x` and row `y` is at index `y * width + x`. The y axis goes down:
//! row 0 is the top of the window.
//!
//! Rectangles. Backgrounds and borders are filled rectangles. A rectangle edge can fall
//! between two pixels, so the edges are rounded to whole pixels. Parts outside the
//! canvas are clipped (not drawn).
//!
//! Text drawing has two steps:
//! 1. The rasterizer (`fontdue`) turns one character into a small bitmap of
//!    coverage values (0 = empty, 255 = full ink). This bitmap is a "glyph".
//! 2. We blend the glyph into the pixel grid, with the coverage as alpha.
//!
//! A font file stores each glyph as outlines: curves that describe its shape.
//! "Rasterize" means to change the outlines into pixels. A pixel on the edge of a curve
//! is partly inside the shape. Its coverage tells how much, so edges look smooth
//! ("anti-aliased").
//!
//! Font metrics. A line of text sits on a baseline. The ascent is the distance from the
//! top of the line to the baseline. The line height is the distance from one baseline
//! to the next. Each glyph has an advance width: the distance to the start of the next glyph.
//!
//! ```text
//!  ─┬─ ──────────────  top of the line box
//!   │ ascent
//!  ─┴─ ──── Hxg ─────  baseline: the tail of "g" goes below it
//!   │ line height
//!  ─┴─ ──── Hxg ─────  next baseline
//! ```
//!
//! Alpha blending. Alpha is the opacity of a color: 0 is fully transparent, 255 is fully
//! opaque. To draw a color with alpha `a` over a pixel, mix the two colors for each
//! channel: `new = (fg * a + bg * (255 - a)) / 255`.
//!
//! Images. An image has its own size. `draw_image` scales it to the rectangle that layout
//! gives, with nearest-neighbor scaling, and blends each pixel with its alpha.
//!
//! Real browsers draw with the GPU, use subpixel positions for glyphs, and use font
//! shaping (HarfBuzz) for ligatures, kerning, and scripts such as Arabic. This toy
//! draws one character at a time on the CPU.

use std::collections::HashMap;

use fontdue::{Font as FontData, FontSettings, Metrics};

use crate::images::Image;

/// A color in the format `0x00RRGGBB`.
/// For example `0x00FF_0000` is red and `0x0000_80FF` is a light blue.
pub type Color = u32;

/// The color white: red, green, and blue at their maximum.
pub const WHITE: Color = 0x00FF_FFFF;

/// A font file plus a cache of glyphs that we rasterized before.
///
/// Rasterization is slow compared to a copy, and a page uses the same letters many times.
/// So each (character, size) pair is rasterized one time.
pub struct Font {
    /// The parsed font file, from `fontdue`.
    data: FontData,
    /// Key: character and pixel size (as bits, because `f32` has no `Hash`).
    /// Value: the glyph metrics and the coverage bitmap.
    cache: HashMap<(char, u32), (Metrics, Vec<u8>)>,
}

impl Font {
    /// Loads a TrueType font file from disk.
    /// Returns `Err` if the file cannot be read or is not a valid font.
    pub fn load(path: &str) -> Result<Font, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("cannot read font {path}: {e}"))?;
        let data = FontData::from_bytes(bytes, FontSettings::default())
            .map_err(|e| format!("cannot parse font {path}: {e}"))?;
        Ok(Font {
            data,
            cache: HashMap::new(),
        })
    }

    /// Returns the metrics and the coverage bitmap of `c` at `size` pixels.
    /// Rasterizes the glyph on the first call and uses the cache after that.
    ///
    /// The metrics give the bitmap size (`width`, `height`), its offset from the pen
    /// position (`xmin`, `ymin`), and the `advance_width`.
    fn glyph(&mut self, c: char, size: f32) -> &(Metrics, Vec<u8>) {
        // Borrow `data` apart from `cache`, so the closure can read the font while the
        // entry holds a mutable borrow of the cache.
        let data = &self.data;
        self.cache
            .entry((c, size.to_bits()))
            .or_insert_with(|| data.rasterize(c, size))
    }

    /// Returns the width of `text` in pixels at `size`.
    ///
    /// The width is the sum of the advance widths of the characters. Layout uses this
    /// to break lines. It does not use kerning (pair adjustments such as "AV").
    pub fn measure(&mut self, text: &str, size: f32) -> f32 {
        text.chars()
            .map(|c| self.glyph(c, size).0.advance_width)
            .sum()
    }

    /// Returns the distance from the top of a line to its baseline.
    ///
    /// The font file gives this value for a size of one em. `fontdue` scales it to
    /// `size`. If the font has no line metrics, 80% of the size is a usual value.
    pub fn ascent(&self, size: f32) -> f32 {
        self.data
            .horizontal_line_metrics(size)
            .map_or(size * 0.8, |m| m.ascent)
    }

    /// Returns the distance from one baseline to the next.
    ///
    /// This is ascent plus descent plus line gap, from the font file. For Arial it is about
    /// 1.15 times the font size. Without line metrics, 1.2 times the size is used.
    pub fn line_height(&self, size: f32) -> f32 {
        self.data
            .horizontal_line_metrics(size)
            .map_or(size * 1.2, |m| m.new_line_size)
    }
}

/// The four faces of one font family. Bold and italic text has different glyphs and
/// different widths, so layout must measure each word with the correct face.
pub struct Fonts {
    /// Index: `bold as usize + 2 * italic as usize`.
    /// So 0 is regular, 1 is bold, 2 is italic, and 3 is bold italic.
    faces: [Font; 4],
}

impl Fonts {
    /// Loads Arial from the macOS system fonts.
    /// Returns `Err` if a file is missing, for example on a system that is not macOS.
    /// Real browsers select a font from the CSS `font-family` list and the installed fonts.
    pub fn load() -> Result<Fonts, String> {
        let dir = "/System/Library/Fonts/Supplemental";
        // The order must match the index formula on `faces`.
        Ok(Fonts {
            faces: [
                Font::load(&format!("{dir}/Arial.ttf"))?,
                Font::load(&format!("{dir}/Arial Bold.ttf"))?,
                Font::load(&format!("{dir}/Arial Italic.ttf"))?,
                Font::load(&format!("{dir}/Arial Bold Italic.ttf"))?,
            ],
        })
    }

    /// Returns the face for the given weight and style.
    pub fn get(&mut self, bold: bool, italic: bool) -> &mut Font {
        &mut self.faces[usize::from(bold) + 2 * usize::from(italic)]
    }
}

/// A grid of pixels that we draw into.
///
/// The browser renders each frame into a `Canvas`. Then the window or the PNG writer
/// copies its pixels.
pub struct Canvas {
    /// Number of pixels in one row.
    pub width: usize,
    /// Number of rows.
    pub height: usize,
    /// `width * height` colors, row by row from the top-left corner.
    pub pixels: Vec<Color>,
}

impl Canvas {
    /// Makes a white canvas of `width` by `height` pixels.
    pub fn new(width: usize, height: usize) -> Canvas {
        Canvas {
            width,
            height,
            pixels: vec![WHITE; width * height],
        }
    }

    /// Sets all pixels to `color`. A new frame starts with this.
    pub fn clear(&mut self, color: Color) {
        self.pixels.fill(color);
    }

    /// Fills a rectangle. Parts outside the canvas are clipped.
    /// `opacity` 255 covers the pixels below. A lower value mixes the color with them.
    ///
    /// `(x, y)` is the top-left corner and `w`, `h` the size, all in device pixels.
    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color, opacity: u8) {
        // Round the edges, not the size. Then two rectangles that touch do not overlap or leave a gap.
        // Clamp each edge to the canvas: below 0 becomes 0, past the end becomes the width
        // or height. This is the clipping.
        let clamp_x = |v: f32| (v.round().max(0.0) as usize).min(self.width);
        let clamp_y = |v: f32| (v.round().max(0.0) as usize).min(self.height);
        // `x0..x1` and `y0..y1` are half-open ranges: they include `x0` but not `x1`.
        let (x0, x1) = (clamp_x(x), clamp_x(x + w));
        let (y0, y1) = (clamp_y(y), clamp_y(y + h));
        if x1 <= x0 || y1 <= y0 {
            return; // Empty, negative, or outside the canvas.
        }
        for row in y0..y1 {
            // One row of the rectangle is one run of adjacent pixels in the `Vec`.
            let pixels = &mut self.pixels[row * self.width + x0..row * self.width + x1];
            // An opaque fill needs no blending, so use the fast `fill`.
            if opacity == 255 {
                pixels.fill(color);
            } else {
                for p in pixels {
                    *p = blend(*p, color, opacity);
                }
            }
        }
    }

    /// Draws `image` scaled to the rectangle at `(x, y)`, `w` by `h` pixels.
    ///
    /// For each canvas pixel in the rectangle, we take the nearest image pixel ("nearest
    /// neighbor" scaling). It is fast and simple; photos that are made much smaller can look rough.
    ///
    /// Real browsers use bilinear or better filters, which mix the nearby image pixels.
    /// Image pixels with alpha 0 leave the canvas as it is.
    pub fn draw_image(&mut self, x: f32, y: f32, w: f32, h: f32, image: &Image) {
        // Nothing to draw. This check also prevents a division by zero below.
        if w <= 0.0 || h <= 0.0 || image.width == 0 || image.height == 0 {
            return;
        }
        // The rectangle in whole canvas pixels, clipped to the canvas. The left and top
        // edges are not clamped to the width and height: then `x0..x1` is empty.
        let x0 = x.round().max(0.0) as usize;
        let y0 = y.round().max(0.0) as usize;
        let x1 = ((x + w).round().max(0.0) as usize).min(self.width);
        let y1 = ((y + h).round().max(0.0) as usize).min(self.height);
        for py in y0..y1 {
            // The image row for the center of this canvas row.
            // `py + 0.5 - y` is the distance of the pixel center from the top edge.
            // Divided by `h`, it is a fraction from 0 to 1. Times the image height, it is
            // an image row. `min` keeps rounding errors inside the image.
            let iy =
                (((py as f32 + 0.5 - y) / h * image.height as f32) as u32).min(image.height - 1);
            for px in x0..x1 {
                // The same mapping for the column.
                let ix =
                    (((px as f32 + 0.5 - x) / w * image.width as f32) as u32).min(image.width - 1);
                let p = image.pixels[(iy * image.width + ix) as usize];
                // Image pixels are 0xAARRGGBB. The top byte is the alpha.
                let alpha = (p >> 24) as u8;
                if alpha == 0 {
                    continue;
                }
                // Remove the alpha byte to get a canvas color, and blend with that alpha.
                let i = py * self.width + px;
                self.pixels[i] = blend(self.pixels[i], p & 0x00FF_FFFF, alpha);
            }
        }
    }

    /// Draws one line of text. `(x, y)` is the top-left corner of the line box.
    ///
    /// `size` is the font size in device pixels. `opacity` multiplies the coverage of
    /// each glyph. The text does not wrap: layout splits lines before it calls this.
    pub fn draw_text(
        &mut self,
        font: &mut Font,
        (x, y): (f32, f32),
        text: &str,
        size: f32,
        color: Color,
        opacity: u8,
    ) {
        // Glyph positions are relative to the baseline, so find the baseline first.
        let baseline = y + font.ascent(size);
        // The pen is the current x position. Each glyph moves it right by its advance width.
        let mut pen_x = x;
        for c in text.chars() {
            let (metrics, bitmap) = font.glyph(c, size);
            // `xmin` is the space between the pen and the left edge of the bitmap.
            // `ymin` is the distance from the baseline to the bottom of the glyph.
            // Pixel rows go down, so the top of the glyph is above the baseline.
            // For a "g", `ymin` is negative: the bitmap goes below the baseline.
            let left = (pen_x + metrics.xmin as f32).round() as i32;
            let top = (baseline - metrics.height as f32 - metrics.ymin as f32).round() as i32;
            let glyph = Glyph {
                left,
                top,
                width: metrics.width,
                height: metrics.height,
                coverage: bitmap,
            };
            self.blend_glyph(&glyph, color, opacity);
            pen_x += metrics.advance_width;
        }
    }

    /// Blends one glyph into the canvas. Each coverage value, times `opacity`, is the
    /// alpha for one pixel. Pixels outside the canvas are skipped.
    fn blend_glyph(&mut self, g: &Glyph, color: Color, opacity: u8) {
        for gy in 0..g.height {
            // Glyph positions can be negative (text above the top edge), so use `i32`.
            let py = g.top + gy as i32;
            if py < 0 || py >= self.height as i32 {
                continue;
            }
            for gx in 0..g.width {
                let px = g.left + gx as i32;
                if px < 0 || px >= self.width as i32 {
                    continue;
                }
                // The glyph coverage and the color opacity together give the alpha.
                // Both are 0 to 255, so the product divided by 255 is also 0 to 255.
                let coverage = u32::from(g.coverage[gy * g.width + gx]);
                let alpha = (coverage * u32::from(opacity) / 255) as u8;
                if alpha == 0 {
                    continue;
                }
                let i = py as usize * self.width + px as usize;
                self.pixels[i] = blend(self.pixels[i], color, alpha);
            }
        }
    }
}

/// A rasterized glyph at a pixel position.
struct Glyph<'a> {
    /// Canvas column of the left edge of the bitmap. Can be negative or past the edge.
    left: i32,
    /// Canvas row of the top edge of the bitmap. Can be negative or past the edge.
    top: i32,
    /// Bitmap width in pixels.
    width: usize,
    /// Bitmap height in pixels.
    height: usize,
    /// One value for each pixel: 0 is empty, 255 is full ink.
    /// Row by row, `width` values in each row.
    coverage: &'a [u8],
}

/// Mixes `fg` over `bg`. `alpha` 0 gives `bg`, 255 gives `fg`.
///
/// For each channel: `(f * a + b * (255 - a)) / 255`. With `a` = 51 (20%), red 255 over
/// red 0 gives `(255 * 51 + 0) / 255` = 51. This is the "over" operator, in sRGB values.
fn blend(bg: Color, fg: Color, alpha: u8) -> Color {
    let a = alpha as u32;
    // Mix one 8-bit channel. `shift` selects it: 16 is red, 8 is green, 0 is blue.
    // The largest product is 255 * 255 + 255 * 0, so `u32` cannot overflow.
    let mix = |shift: u32| {
        let b = (bg >> shift) & 0xFF;
        let f = (fg >> shift) & 0xFF;
        ((f * a + b * (255 - a)) / 255) << shift
    };
    // Put the three channels back together. The top byte stays 0.
    mix(16) | mix(8) | mix(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The color black: all channels 0.
    const BLACK: Color = 0x0000_0000;

    // Alpha 0 and 255 give the two input colors. Alpha 51 (20%) mixes each channel.
    #[test]
    fn blend_ends_and_middle() {
        assert_eq!(blend(WHITE, BLACK, 0), WHITE);
        assert_eq!(blend(WHITE, BLACK, 255), BLACK);
        assert_eq!(blend(0x00FF_0000, 0x0000_00FF, 51), 0x00CC_0033);
    }

    // A rectangle partly outside the canvas draws only its visible pixels, and a
    // half-opaque fill mixes with the white below.
    #[test]
    fn fill_rect_clips_and_blends() {
        let mut c = Canvas::new(4, 4);
        c.fill_rect(-2.0, 2.0, 4.0, 10.0, BLACK, 255);
        let black: Vec<usize> = (0..16).filter(|&i| c.pixels[i] == BLACK).collect();
        assert_eq!(black, vec![8, 9, 12, 13]);

        c.fill_rect(3.0, 0.0, 1.0, 1.0, BLACK, 128);
        assert_eq!(c.pixels[3], 0x007F_7F7F);
    }

    // A negative width or height draws nothing and does not panic.
    #[test]
    fn fill_rect_with_negative_size_draws_nothing() {
        let mut c = Canvas::new(4, 4);
        c.fill_rect(3.0, 0.0, -2.0, 2.0, BLACK, 255);
        c.fill_rect(0.0, 3.0, 2.0, -2.0, BLACK, 255);
        assert!(c.pixels.iter().all(|&p| p == WHITE));
    }

    // Nearest-neighbor scaling repeats each image pixel, and alpha 0 leaves the canvas as it is.
    #[test]
    fn draw_image_scales_and_blends() {
        // A 2x1 image: opaque red, then fully transparent.
        let image = Image {
            width: 2,
            height: 1,
            pixels: vec![0xFFFF_0000, 0x0000_FF00],
        };
        let mut c = Canvas::new(4, 2);
        c.draw_image(0.0, 0.0, 4.0, 2.0, &image);
        // Each image pixel covers 2x2 canvas pixels. The transparent half leaves white.
        assert_eq!(&c.pixels[..4], &[0x00FF_0000, 0x00FF_0000, WHITE, WHITE]);
        assert_eq!(&c.pixels[4..], &[0x00FF_0000, 0x00FF_0000, WHITE, WHITE]);
    }
}
