//! Inline layout: text flows in lines.
//!
//! ```text
//! run of inline style nodes  --layout_inline-->  anonymous box with lines of fragments
//! ```
//!
//! We walk the inline content in order and place one word at a time. Each word
//! goes after the previous word, with one space between them. If the word does
//! not fit in the line, a new line starts.
//!
//! When a line is full, we finish it:
//! - Height. Words with different font sizes can share a line. All words sit on one
//!   baseline. The line is tall enough for the highest ascent and the deepest descent.
//!
//!   ```text
//!   ascent  ┌ Big small ┐
//!   baseline├─────────── ┤  <- all words sit on this line
//!   descent └ g     g    ┘
//!   ```
//! - Alignment. `text-align: center` or `right` moves all words in the line.
//!
//! Inline elements (`<span>`, `<b>`, `<a>`) make no boxes here. Their style
//! (font size, bold, italic) goes to the words of their text.
//!
//! Fonts: a font face is one set of glyph shapes, for example "Arial Bold". This toy has
//! four faces: regular, bold, italic, and bold italic. To measure a word, layout adds the
//! advance widths of its glyphs at the font size. The advance width is the distance from
//! the start of one glyph to the start of the next.
//!
//! Font metrics: the ascent is the distance from the top of a line to the baseline. The
//! descent is the distance from the baseline to the bottom of the line. Letters such as "g"
//! and "p" go below the baseline. The line height of a font is ascent plus descent, plus
//! some extra space (the line gap).
//!
//! Whitespace: in normal text, HTML collapses each sequence of spaces, tabs, and newlines to
//! one space. A line can break at each space. With `white-space: pre` (the `<pre>` element),
//! all spaces stay, and only a newline character starts a new line.
//!
//! Line breaks: `<br>` ends the current line. Two `<br>` in a row make an empty line, as
//! high as one line of the current font.
//!
//! Images: an `<img>` is a "replaced element". Its content comes from outside the document.
//! Inline layout places it like one large word. Its bottom sits on the baseline. A missing
//! image shows its `alt` text.
//!
//! A real browser also breaks lines inside long words, hyphenates, handles text from right
//! to left, shapes complex scripts (ligatures, Arabic, Indic scripts), and supports
//! `vertical-align`, `line-height`, and inline padding and borders. This toy does none of
//! these.

use std::rc::Rc;

use super::{BoxKind, Ctx, FontStyle, Fragment, ImageFragment, LayoutBox, Line, Measure, Rect};
use crate::canvas::Fonts;
use crate::html::{Element, NodeKind, is_html_whitespace};
use crate::images::Image;
use crate::style::{ComputedStyle, Length, StyledNode, TextAlign};

/// Lays out a run of inline nodes in lines, inside an anonymous box at `(x, y)` that is `width` wide.
/// Returns `None` if the run makes no lines (for example, it is only whitespace).
///
/// `align` is the `text-align` of the block that contains the run.
pub fn layout_inline(
    run: &[&StyledNode],
    align: TextAlign,
    x: f32,
    y: f32,
    width: f32,
    ctx: &mut Ctx,
) -> Option<LayoutBox> {
    let mut builder = LineBuilder {
        fonts: ctx.fonts,
        measure: ctx.measure,
        x,
        width,
        align,
        line_top: y,
        lines: Vec::new(),
        current: Vec::new(),
        images: Vec::new(),
        cursor: 0.0,
        pending_space: false,
        after_image: false,
    };
    for node in run {
        builder.add_node(node);
    }
    // The last line is not full, but it ends here. An empty last line is not added.
    builder.finish_line(None);

    if builder.lines.is_empty() {
        return None;
    }
    // The box is as high as all its lines: `line_top` is now the bottom of the last line.
    let mut b = LayoutBox::new(BoxKind::Anonymous);
    b.content = Rect {
        x,
        y,
        width,
        height: builder.line_top - y,
    };
    b.lines = builder.lines;
    Some(b)
}

/// A word in the current line, before the line is finished.
struct Word {
    /// The text and style of the word. Its x is relative to the line start, and its y is not
    /// set yet: the line height is not known until the line is full.
    fragment: Fragment,
    /// The word had a space before it. When fragments join, the space stays.
    space_before: bool,
    /// The word can join the fragment before it. Not after an image: the joined text would
    /// be drawn over the image.
    joinable: bool,
}

/// The state of inline layout while it fills lines with words and images.
///
/// Words go into `current` and images into `images`. When a line is full, `finish_line`
/// moves them into a `Line` in `lines`.
struct LineBuilder<'f> {
    /// The font faces, to measure words and read ascent and descent.
    fonts: &'f mut Fonts,
    /// Table layout measures a cell (see `Ctx::measure`).
    measure: Measure,
    /// The left edge of the lines, in page coordinates.
    x: f32,
    /// The width of the lines. A word that ends past this width goes to the next line.
    width: f32,
    /// The `text-align` value for all lines.
    align: TextAlign,
    /// The top of the current line.
    line_top: f32,
    /// The finished lines.
    lines: Vec<Line>,
    /// The words in the current line.
    current: Vec<Word>,
    /// The images in the current line.
    images: Vec<ImageFragment>,
    /// The x position for the next word, relative to the line start.
    cursor: f32,
    /// Whitespace came after the last word. If another word follows on the same line, put a space.
    pending_space: bool,
    /// The last item in the line is an image.
    after_image: bool,
}

impl LineBuilder<'_> {
    /// Adds one inline node and all its descendants, in document order.
    fn add_node(&mut self, node: &StyledNode) {
        match &node.node.kind {
            NodeKind::Text(text) if node.style.pre => self.add_pre_text(text, node),
            NodeKind::Text(text) => self.add_text(text, node),
            // `<br>` ends the line. If the line is empty, it still has the height of the font.
            _ if node.node.tag() == Some("br") => self.finish_line(Some(font_style(&node.style))),
            NodeKind::Element(e) if e.tag == "img" => self.add_image(node, e),
            // An inline element such as `<span>` makes no box. Its text children carry its
            // style, because each text node inherits the style of its parent element.
            _ => {
                for child in &node.children {
                    self.add_node(child);
                }
            }
        }
    }

    /// Adds normal text: whitespace collapses, and lines can break at each space.
    ///
    /// Example: `"  one \n two"` gives the words `one` and `two`, with one space before
    /// each. The space before `one` shows only if a word comes before it on the line.
    fn add_text(&mut self, text: &str, node: &StyledNode) {
        // Whitespace at the start separates this text from the word before it, also when
        // that word is in another element: `<b>a</b> b`.
        if text.starts_with(is_html_whitespace) {
            self.pending_space = true;
        }
        // Splitting on each whitespace character gives empty strings between two adjacent
        // whitespace characters. Dropping them collapses the whitespace.
        let words = text.split(is_html_whitespace).filter(|w| !w.is_empty());
        for (i, word) in words.enumerate() {
            if i > 0 {
                self.pending_space = true;
            }
            self.add_word(word, node, true);
        }
        if text.ends_with(is_html_whitespace) {
            self.pending_space = true;
        }
    }

    /// Adds `white-space: pre` text: spaces stay, and only `\n` starts a new line.
    ///
    /// Each segment between two newlines becomes one word that does not wrap. A long line
    /// in a `<pre>` overflows to the right, as in browsers.
    fn add_pre_text(&mut self, text: &str, node: &StyledNode) {
        let font = font_style(&node.style);
        // A tab becomes eight spaces. Real browsers move to the next tab stop, a multiple of
        // eight space widths. This toy does not count columns.
        for (i, segment) in text.replace('\t', "        ").split('\n').enumerate() {
            // Each `\n` ends a line. The font gives an empty line its height.
            if i > 0 {
                self.finish_line(Some(font));
            }
            if !segment.is_empty() {
                self.add_word(segment, node, false);
            }
        }
    }

    /// Returns true if the current line has no words and no images.
    fn line_is_empty(&self) -> bool {
        self.current.is_empty() && self.images.is_empty()
    }

    /// Places an image like a big word. Without a loaded image, shows the `alt` text.
    ///
    /// The image goes on the current line if it fits, else on a new line. Its y position is
    /// set when the line is finished.
    fn add_image(&mut self, node: &StyledNode, element: &Element) {
        // The image did not load (or is still loading). The `alt` text takes its place.
        let Some(image) = &node.image else {
            if let Some(alt) = element.attr("alt").filter(|a| !a.trim().is_empty()) {
                self.add_text(alt, node);
            }
            return;
        };
        let (width, height) = image_size(&node.style, image, self.width, self.measure);
        // The space before the image has the width of a space in the image's font.
        let font = font_style(&node.style);
        let mut space = if self.pending_space && !self.line_is_empty() {
            self.fonts
                .get(font.bold, font.italic)
                .measure(" ", font.size)
        } else {
            0.0
        };
        // Wrap if the image does not fit. An image wider than the line, on an empty line,
        // stays there and overflows: a new line would not make more space.
        if !self.line_is_empty() && self.cursor + space + width > self.width {
            self.finish_line(None);
            space = 0.0;
        }
        self.cursor += space;
        self.images.push(ImageFragment {
            rect: Rect {
                x: self.cursor,
                y: 0.0, // Set when the line is finished.
                width,
                height,
            },
            image: Rc::clone(image),
            link: node.link.clone(),
        });
        self.cursor += width;
        self.pending_space = false;
        self.after_image = true;
    }

    /// Places one word. If `wrap` is true and the word does not fit, it goes to a new line.
    ///
    /// The word gets an x position relative to the line start. Its y position and baseline
    /// are set when the line is finished.
    fn add_word(&mut self, word: &str, node: &StyledNode, wrap: bool) {
        let style = &node.style;
        let font = font_style(style);
        let line_is_empty = self.line_is_empty();
        // Measure the word: the sum of the advance widths of its glyphs at this size.
        let face = self.fonts.get(font.bold, font.italic);
        let width = face.measure(word, font.size);
        // The space before the word uses the word's font. No space at the start of a line.
        let mut space = if self.pending_space && !line_is_empty {
            face.measure(" ", font.size)
        } else {
            0.0
        };

        // Word wrapping. A word on an empty line stays, also if it is too wide: a new line
        // would not make more space. So a min-content layout (width 0) puts one word on
        // each line.
        if wrap && !line_is_empty && self.cursor + space + width > self.width {
            self.finish_line(None);
            space = 0.0; // A space at the start of a line is not shown.
        }

        self.cursor += space;
        self.current.push(Word {
            fragment: Fragment {
                text: word.to_string(),
                x: self.cursor,
                y: 0.0, // Set when the line is finished.
                width,
                baseline: 0.0, // Set when the line is finished.
                font,
                color: style.color,
                underline: style.underline,
                link: node.link.clone(),
            },
            space_before: space > 0.0,
            joinable: !self.after_image,
        });
        self.cursor += width;
        self.pending_space = false;
        self.after_image = false;
    }

    /// Finishes the current line: computes its height, aligns it, and starts a new line.
    /// `empty_font` gives the height of the line if it has no words (for `<br><br>`).
    /// With `None`, an empty line is not added.
    ///
    /// Only now can the words get their y positions: the line height depends on the
    /// largest font in the line, and a large word can come at the end.
    fn finish_line(&mut self, empty_font: Option<FontStyle>) {
        // Take the line content out of the builder, and reset the builder for the next line.
        let words = std::mem::take(&mut self.current);
        let images = std::mem::take(&mut self.images);
        let line_width = self.cursor;
        self.cursor = 0.0;
        self.pending_space = false;
        self.after_image = false;

        // The highest ascent and the deepest descent of the fonts in the line.
        let line_fonts: Vec<FontStyle> = if words.is_empty() && images.is_empty() {
            match empty_font {
                Some(font) => vec![font],
                None => return,
            }
        } else {
            words.iter().map(|w| w.fragment.font).collect()
        };
        let mut ascent: f32 = 0.0;
        let mut descent: f32 = 0.0;
        for f in &line_fonts {
            let face = self.fonts.get(f.bold, f.italic);
            let a = face.ascent(f.size);
            ascent = ascent.max(a);
            // The part of the font's line height below the baseline. It includes the line
            // gap, so lines of one font are `line_height` apart.
            descent = descent.max(face.line_height(f.size) - a);
        }
        // An image sits on the baseline, so all its height is above the baseline.
        for image in &images {
            ascent = ascent.max(image.rect.height);
        }
        // `text-align`: move the full line right by part of the free space. Center uses half
        // of it, right uses all of it. A line wider than the box does not move left.
        let shift = match self.align {
            TextAlign::Left => 0.0,
            TextAlign::Center => (self.width - line_width) / 2.0,
            TextAlign::Right => self.width - line_width,
        }
        .max(0.0);

        let mut fragments: Vec<Fragment> = Vec::new();
        for word in words {
            let mut f = word.fragment;
            let face = self.fonts.get(f.font.bold, f.font.italic);
            // From line coordinates to page coordinates: add the line start and the shift.
            f.x += self.x + shift;
            // Put the baseline of each word on the baseline of the line.
            // The baseline is `ascent` below the line top. The word's top is its own ascent
            // above the baseline, so a small word starts lower than a big word.
            f.y = self.line_top + ascent - face.ascent(f.font.size);
            f.baseline = self.line_top + ascent;
            match fragments.last_mut() {
                // Join words with the same font and color. Then there are fewer fragments to draw.
                Some(last)
                    if word.joinable
                        && last.font == f.font
                        && last.color == f.color
                        && last.underline == f.underline
                        && last.link == f.link =>
                {
                    if word.space_before {
                        last.text.push(' ');
                    }
                    last.text.push_str(&f.text);
                    // The joined fragment ends where the new word ends.
                    last.width = f.x + f.width - last.x;
                }
                _ => fragments.push(f),
            }
        }

        // Images get the same shift. Their bottom edge goes on the baseline.
        let images = images
            .into_iter()
            .map(|mut image| {
                image.rect.x += self.x + shift;
                image.rect.y = self.line_top + ascent - image.rect.height;
                image
            })
            .collect();

        // Add the line, and move the top of the next line below it.
        let height = ascent + descent;
        self.lines.push(Line {
            rect: Rect {
                x: self.x,
                y: self.line_top,
                width: self.width,
                height,
            },
            fragments,
            images,
        });
        self.line_top += height;
    }
}

/// The size of an image in CSS pixels.
///
/// Without other information, it is the size of the image file (one image pixel is one CSS pixel).
/// CSS `width` and `height` change it. (The HTML `width` and `height` attributes are presentational
/// hints, so they are in the style too.) If only one is given, the other keeps the shape (aspect
/// ratio) of the image. `max-width` can make it smaller.
///
/// Example: a 400x200 image with `width: 100px` is 100x50. With `max-width: 100%` in a
/// container 300px wide, it is 300x150.
///
/// `container` is the line width, for percentages. `measure` tells if table layout measures
/// a cell.
fn image_size(
    style: &ComputedStyle,
    image: &Image,
    container: f32,
    measure: Measure,
) -> (f32, f32) {
    // Turns a CSS `width` or `max-width` into pixels. `None` means "no value".
    let css_width = |l: Length| match l {
        Length::Px(v) => Some(v),
        // While table layout measures a cell, a percentage width can shrink to 0, and at
        // most wants the natural width.
        Length::Percent(_) if measure == Measure::MinContent => Some(0.0),
        Length::Percent(_) if measure == Measure::MaxContent => None,
        Length::Percent(p) => Some(container * p / 100.0),
        Length::Auto => None,
    };
    let width = css_width(style.width);
    // A percentage height needs the container height, which is not known. It counts as auto.
    let height = match style.height {
        Length::Px(v) => Some(v),
        _ => None,
    };

    // The aspect ratio is height / width. An image 0 pixels wide gets ratio 1, so that the
    // division cannot give infinity.
    let (iw, ih) = (image.width as f32, image.height as f32);
    let ratio = if iw > 0.0 { ih / iw } else { 1.0 };
    let (mut w, mut h) = match (width, height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, w * ratio),
        (None, Some(h)) if ratio > 0.0 => (h / ratio, h),
        // An image 0 pixels high has no ratio to keep.
        (None, Some(h)) => (iw, h),
        (None, None) => (iw, ih),
    };
    // `max-width` scales both sides by one factor, so the aspect ratio stays.
    if let Some(max) = css_width(style.max_width)
        && w > max
    {
        h *= max / w;
        w = max;
    }
    (w, h)
}

/// Takes the font properties from a computed style.
fn font_style(style: &ComputedStyle) -> FontStyle {
    FontStyle {
        size: style.font_size,
        bold: style.bold,
        italic: style.italic,
    }
}
