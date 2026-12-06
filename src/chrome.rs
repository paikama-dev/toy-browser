//! The browser "chrome": the bar above the page, with back and forward buttons and the
//! address bar. ("Chrome" is the general name for the user interface around web content.)
//!
//! ```text
//! ┌──────────────────────────────────────────────────────────┐
//! │ [<] [>]  [ https://example.com/                        ] │  <- HEIGHT
//! ├──────────────────────────────────────────────────────────┤
//! │ page                                                     │
//! ```
//!
//! The word "chrome" is older than the Google Chrome browser. It means the frame, the
//! buttons, and the bars that the browser draws. The page cannot change the chrome, so the
//! user can trust what the address bar shows.
//!
//! The chrome is not HTML. We draw it with the canvas directly, on top of the page.
//! All sizes are in CSS pixels.
//!
//! Hit testing: a click gives a point. `hit` finds the control under that point. A point
//! below the bar belongs to the page, and the browser does a second hit test on the layout.
//!
//! Address bar editing: a click selects all the text, so the first typed key replaces the
//! URL. The field has no cursor movement; typing adds at the end.
//!
//! A real browser builds its chrome with a GUI toolkit (or with HTML, as Firefox does). It has
//! tabs, menus, a text field with a movable cursor, and URL suggestions. This toy has none of
//! those.

use crate::canvas::{Canvas, Font, Fonts};
use crate::layout::Rect;

/// The height of the bar. The page starts below it.
pub const HEIGHT: f32 = 40.0;
/// The font size of the button labels and the address text.
const FONT_SIZE: f32 = 14.0;

// Colors in the canvas format 0x00RRGGBB.
/// The background of the bar.
const BAR_COLOR: u32 = 0x00E8_E8E8;
/// The line below the bar, and the border of the address field without focus.
const LINE_COLOR: u32 = 0x00C0_C0C0;
/// The address text, the caret, and an enabled button label.
const TEXT_COLOR: u32 = 0x0020_2020;
/// The label of a button with nowhere to go.
const DISABLED_COLOR: u32 = 0x00A0_A0A0;
/// The border of the address field with focus (blue).
const FOCUS_COLOR: u32 = 0x003B_82F6;
/// The background of selected text (light blue).
const SELECTION_COLOR: u32 = 0x00B4_D5FE;

/// The text field at the top. When it has focus, keys edit its text.
///
/// "Focus" means that keyboard input goes to this field. Without focus, keys scroll the page.
#[derive(Debug, Default)]
pub struct AddressBar {
    /// The text in the field: the page URL, or what the user types.
    pub text: String,
    /// True while the user edits the field.
    pub focused: bool,
    /// All text is selected: the next typed character replaces it.
    all_selected: bool,
}

impl AddressBar {
    /// Gives the field focus and selects all its text, as browsers do on a click or Cmd+L.
    pub fn focus(&mut self) {
        self.focused = true;
        self.all_selected = true;
    }

    /// Removes the focus and shows `url`.
    ///
    /// The browser calls this after each page load, and when the user presses Escape. Any
    /// text that the user typed is lost.
    pub fn show(&mut self, url: &str) {
        self.focused = false;
        self.all_selected = false;
        self.text = url.to_string();
    }

    /// Adds the typed text `s` at the end. If all text is selected, `s` replaces it.
    pub fn insert(&mut self, s: &str) {
        if self.all_selected {
            self.text.clear();
            self.all_selected = false;
        }
        self.text.push_str(s);
    }

    /// Removes the last character. If all text is selected, removes all text.
    pub fn backspace(&mut self) {
        if self.all_selected {
            self.text.clear();
            self.all_selected = false;
        } else {
            // `pop` removes one `char`, not one byte, so a non-ASCII letter goes in one step.
            self.text.pop();
        }
    }

    /// Returns the URL to load. Text without a scheme gets `https://`.
    ///
    /// ```text
    /// " http://a.com/x "   -> "http://a.com/x"
    /// "wikipedia.org"      -> "https://wikipedia.org"
    /// ```
    pub fn url_text(&self) -> String {
        let text = self.text.trim();
        // "example.com/?u=http://x" has "://", but no scheme at the start.
        let has_scheme = text
            .split_once("://")
            .is_some_and(|(scheme, _)| crate::url::is_scheme(scheme));
        if has_scheme {
            text.to_string()
        } else {
            format!("https://{text}")
        }
    }
}

/// The part of the chrome at a point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    /// The back button.
    Back,
    /// The forward button.
    Forward,
    /// The address field.
    Address,
    /// In the bar, but not on a control.
    Bar,
    /// Below the bar: the page.
    Page,
}

/// The rectangle of the back button, in window CSS pixels.
fn back_rect() -> Rect {
    Rect {
        x: 8.0,
        y: 8.0,
        width: 24.0,
        height: 24.0,
    }
}

/// The rectangle of the forward button: the size of the back button, 4px to its right.
fn forward_rect() -> Rect {
    Rect {
        x: 36.0,
        ..back_rect()
    }
}

/// The rectangle of the address field in a window `width` CSS pixels wide.
///
/// It starts at x = 68 and leaves an 8px gap at the right edge. The field gets wider with
/// the window. `max(0.0)` keeps the width positive in a very narrow window.
fn address_rect(width: f32) -> Rect {
    Rect {
        x: 68.0,
        y: 6.0,
        width: (width - 68.0 - 8.0).max(0.0),
        height: 28.0,
    }
}

/// Returns what is at `(x, y)` in a window `width` CSS pixels wide.
///
/// This is hit testing: find the object under a point. The controls do not overlap, so
/// the order of the tests does not change the result.
pub fn hit(x: f32, y: f32, width: f32) -> Hit {
    // The bar covers `0 <= y < HEIGHT`. All points below it belong to the page.
    if y >= HEIGHT {
        Hit::Page
    } else if back_rect().contains(x, y) {
        Hit::Back
    } else if forward_rect().contains(x, y) {
        Hit::Forward
    } else if address_rect(width).contains(x, y) {
        Hit::Address
    } else {
        Hit::Bar
    }
}

/// The state that the chrome shows.
///
/// The browser makes this for each frame. The chrome keeps no state of its own between frames.
pub struct ChromeState<'a> {
    /// The address field: its text, focus, and selection.
    pub address: &'a AddressBar,
    /// The back button is enabled.
    pub can_go_back: bool,
    /// The forward button is enabled.
    pub can_go_forward: bool,
}

/// Draws the bar at the top of `canvas`. `width` is the window width in CSS pixels.
///
/// `scale` is the number of device pixels in one CSS pixel (2.0 on most Retina screens).
/// All positions are in CSS pixels, and each drawing call multiplies them by `scale`.
pub fn draw(canvas: &mut Canvas, fonts: &mut Fonts, scale: f32, width: f32, state: &ChromeState) {
    // Fills `r` (in CSS pixels) with an opaque `color`. Opacity 255 means no transparency.
    let fill = |canvas: &mut Canvas, r: Rect, color: u32| {
        canvas.fill_rect(
            r.x * scale,
            r.y * scale,
            r.width * scale,
            r.height * scale,
            color,
            255,
        );
    };
    let font = fonts.get(false, false);
    let size = FONT_SIZE * scale;
    // The y position that centers one line of text in `r`.
    // The free space is the box height less the line height. Half of it goes above the text.
    let text_top =
        |font: &Font, r: Rect| (r.y + (r.height - font.line_height(FONT_SIZE)) / 2.0) * scale;

    // The bar, with a line at its bottom.
    let bar = Rect {
        x: 0.0,
        y: 0.0,
        width,
        height: HEIGHT,
    };
    fill(canvas, bar, BAR_COLOR);
    fill(
        canvas,
        Rect {
            y: HEIGHT - 1.0,
            height: 1.0,
            ..bar
        },
        LINE_COLOR,
    );

    // Back and forward buttons. A button with nowhere to go is gray.
    for (rect, label, enabled) in [
        (back_rect(), "<", state.can_go_back),
        (forward_rect(), ">", state.can_go_forward),
    ] {
        // Center the label: half of the free width goes on each side of the text.
        let label_x = (rect.x + (rect.width - font.measure(label, FONT_SIZE)) / 2.0) * scale;
        let color = if enabled { TEXT_COLOR } else { DISABLED_COLOR };
        canvas.draw_text(
            font,
            (label_x, text_top(font, rect)),
            label,
            size,
            color,
            255,
        );
    }

    // The address field: a border, then a white inside.
    // Fill the full field with the border color, then fill a smaller white rectangle on
    // top. The ring of border color that stays visible is the border.
    let field = address_rect(width);
    let address = state.address;
    let border = if address.focused { 2.0 } else { 1.0 };
    let border_color = if address.focused {
        FOCUS_COLOR
    } else {
        LINE_COLOR
    };
    fill(canvas, field, border_color);
    // The inside is smaller by the border width on each of the two sides.
    fill(
        canvas,
        Rect {
            x: field.x + border,
            y: field.y + border,
            width: field.width - 2.0 * border,
            height: field.height - 2.0 * border,
        },
        0x00FF_FFFF,
    );

    // The text. If it is too long, cut it: when editing, show the end, where the typing is.
    // An 8px space stays between the text and each side of the field.
    let text_x = field.x + 8.0;
    let max_width = field.width - 16.0;
    let shown = fit(font, &address.text, max_width, address.focused);
    let shown_width = font.measure(&shown, FONT_SIZE);
    // Draw the selection behind the text, so the text stays readable on top of it.
    if address.focused && address.all_selected && !shown.is_empty() {
        let selection = Rect {
            x: text_x,
            y: field.y + 6.0,
            width: shown_width,
            height: field.height - 12.0,
        };
        fill(canvas, selection, SELECTION_COLOR);
    }
    canvas.draw_text(
        font,
        (text_x * scale, text_top(font, field)),
        &shown,
        size,
        TEXT_COLOR,
        255,
    );
    // The caret is the thin vertical line that shows where typed text goes. Typing always
    // adds at the end, so the caret sits 1px after the last character.
    if address.focused && !address.all_selected {
        let caret = Rect {
            x: text_x + shown_width + 1.0,
            y: field.y + 6.0,
            width: 1.0,
            height: field.height - 12.0,
        };
        fill(canvas, caret, TEXT_COLOR);
    }
}

/// Cuts `text` to fit in `max_width`, with "…" where text is missing.
/// `keep_end` keeps the end of the text; otherwise the start stays.
///
/// `max_width` is in CSS pixels at `FONT_SIZE`. Returns an empty string if not even one
/// character fits next to the "…".
fn fit(font: &mut Font, text: &str, max_width: f32, keep_end: bool) -> String {
    if font.measure(text, FONT_SIZE) <= max_width {
        return text.to_string();
    }
    // The width of a text is the sum of the widths of its characters. So take characters
    // from the end that stays, until the next one does not fit next to the "…".
    let mut space = max_width - font.measure("…", FONT_SIZE);
    // `measure` takes a `&str`. `buf` holds the UTF-8 bytes of one `char` (at most 4).
    let mut buf = [0u8; 4];
    let mut fits = |c: char| {
        space -= font.measure(c.encode_utf8(&mut buf), FONT_SIZE);
        space >= 0.0
    };
    if keep_end {
        // Walk from the last character to the first. The last one that fits gives the byte
        // index where the kept text starts.
        match text
            .char_indices()
            .rev()
            .take_while(|&(_, c)| fits(c))
            .last()
        {
            Some((start, _)) => format!("…{}", &text[start..]),
            None => String::new(),
        }
    } else {
        // Walk from the first character. The kept text ends after the last character that
        // fits: its byte index plus its UTF-8 length.
        match text.char_indices().take_while(|&(_, c)| fits(c)).last() {
            Some((i, c)) => format!("{}…", &text[..i + c.len_utf8()]),
            None => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Typing replaces selected text, backspace edits, and `url_text` adds a scheme only when
    // the text does not start with one.
    #[test]
    fn address_bar_editing() {
        let mut bar = AddressBar::default();
        bar.show("https://example.com/");
        bar.focus();
        bar.insert("w"); // Typing replaces the selected text.
        bar.insert("ikipedia.org");
        assert_eq!(bar.text, "wikipedia.org");
        bar.backspace();
        assert_eq!(bar.text, "wikipedia.or");
        assert_eq!(bar.url_text(), "https://wikipedia.or");

        bar.focus();
        bar.backspace(); // Backspace removes the selected text.
        assert_eq!(bar.text, "");
        bar.insert(" http://a.com/x ");
        assert_eq!(bar.url_text(), "http://a.com/x");

        bar.focus();
        bar.insert("a.com/?u=http://x");
        assert_eq!(bar.url_text(), "https://a.com/?u=http://x");
    }

    // Each point maps to the correct control, and the edge `y == HEIGHT` belongs to the page.
    #[test]
    fn hit_areas() {
        assert_eq!(hit(10.0, 10.0, 800.0), Hit::Back);
        assert_eq!(hit(40.0, 10.0, 800.0), Hit::Forward);
        assert_eq!(hit(400.0, 20.0, 800.0), Hit::Address);
        assert_eq!(hit(797.0, 20.0, 800.0), Hit::Bar);
        assert_eq!(hit(400.0, 40.0, 800.0), Hit::Page);
    }

    // A long URL is cut at the correct end, with "…", and the result fits the width.
    #[test]
    fn fit_cuts_long_text() {
        let mut fonts = Fonts::load().unwrap();
        let font = fonts.get(false, false);
        assert_eq!(fit(font, "short", 100.0, false), "short");
        let long = "https://example.com/a/very/long/path/that/does/not/fit";
        let start = fit(font, long, 100.0, false);
        let end = fit(font, long, 100.0, true);
        assert!(start.starts_with("https://") && start.ends_with('…'));
        assert!(end.starts_with('…') && end.ends_with("fit"));
        assert!(font.measure(&start, FONT_SIZE) <= 100.0);
    }
}
