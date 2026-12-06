//! The browser: the current page and the scroll position.
//!
//! ```text
//! keys and mouse wheel (app.rs) --> Browser --> Page (DOM, style, layout)
//!                                           --> scroll
//!                                   Browser::render --> Canvas
//! ```
//!
//! The browser is the "shell" around the page. A page holds one document. The shell holds
//! the state that is not part of the document: the scroll position and the window size.
//!
//! This module has no window code. The window (`app.rs`) turns keyboard and mouse wheel
//! events into calls such as `scroll_by`. Then `--screenshot` and the tests can use the
//! browser without a window.
//!
//! Loading a page blocks: the window does not open until the page is ready.
//! Real browsers load pages on other threads, and show the page while it loads.
//!
//! Scrolling: the page is taller than the window, so the window shows one part of it. That
//! visible part is the "viewport". The scroll value is the page y that shows at the top of
//! the viewport.

use crate::canvas::{Canvas, Fonts};
use crate::page::Page;
use crate::paint;
use crate::style;
use crate::url::Url;

/// The browser shell: one window with one page.
pub struct Browser {
    /// The loaded fonts. Layout measures text with them, and paint draws text with them.
    fonts: Fonts,
    /// The page that the window shows now.
    page: Page,
    /// How far the page is scrolled, in CSS pixels from its top.
    scroll: f32,
    /// The largest scroll value: page height less viewport height. Updated on each render.
    max_scroll: f32,
    /// The viewport size in CSS pixels, from the last render.
    viewport: (f32, f32),
    /// The pixels of the last frame. A new frame of the same size uses them again.
    canvas: Canvas,
}

impl Browser {
    /// Starts the browser and loads `url`.
    ///
    /// Returns `Err` if `url` does not load, for example for a host that does not exist.
    pub fn new(fonts: Fonts, url: &Url) -> Result<Browser, String> {
        let user_agent = style::user_agent_stylesheet();
        let page = Page::load(url, &user_agent)?;
        Ok(Browser {
            fonts,
            page,
            scroll: 0.0,
            max_scroll: f32::MAX,
            viewport: (0.0, 0.0),
            canvas: Canvas::new(0, 0),
        })
    }

    /// The title of the current page. The window shows it in its title bar.
    pub fn title(&self) -> &str {
        &self.page.title
    }

    /// Scrolls by `dy` CSS pixels. A positive value moves down the page.
    ///
    /// The result stays in `0..=max_scroll`: the top of the page cannot go below the top of
    /// the viewport, and the bottom of the page cannot go above the bottom of the viewport.
    pub fn scroll_by(&mut self, dy: f32) {
        self.scroll = (self.scroll + dy).min(self.max_scroll).max(0.0);
    }

    /// The viewport height in CSS pixels, for scrolling by one page.
    pub fn viewport_height(&self) -> f32 {
        self.viewport.1
    }

    /// Draws one frame of the page.
    /// `width` and `height` are in device pixels. `scale` is device pixels in one CSS pixel.
    ///
    /// A high-density screen has 2 device pixels for each CSS pixel. Layout works in CSS
    /// pixels, so a page has the same size on all screens. Paint multiplies by `scale`.
    pub fn render(&mut self, width: usize, height: usize, scale: f32) -> &Canvas {
        // The viewport is the full window, in CSS pixels.
        let viewport_width = width as f32 / scale;
        let viewport_height = height as f32 / scale;
        self.viewport = (viewport_width, viewport_height);

        // A page shorter than the viewport cannot scroll: its maximum scroll is 0.
        let layout = self.page.layout(&mut self.fonts, viewport_width);
        self.max_scroll = (layout.content.height - viewport_height).max(0.0);
        // A new width can make the page shorter, so the old scroll value can be too large.
        self.scroll = self.scroll.min(self.max_scroll);

        // Make a new canvas only when the window size changes.
        if (self.canvas.width, self.canvas.height) != (width, height) {
            self.canvas = Canvas::new(width, height);
        }
        let canvas = &mut self.canvas;
        // Scrolling moves the page up: a page scrolled by 100px draws 100px higher.
        paint::draw(canvas, &mut self.fonts, layout, scale, -self.scroll);
        canvas
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Makes a browser for a local file with `html` as its content, in a new folder for each test.
    fn browser_for(name: &str, html: &str) -> (Browser, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("toy-browser-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, html).unwrap();
        let url = Url::parse(&format!("file://{}", path.display())).unwrap();
        (Browser::new(Fonts::load().unwrap(), &url).unwrap(), dir)
    }

    // The scroll value stays between 0 and `max_scroll`, whatever the scroll amount.
    #[test]
    fn scroll_stays_in_range() {
        let many_lines = "<p>line</p>".repeat(200);
        let (mut b, dir) = browser_for("long.html", &many_lines);
        b.render(800, 600, 1.0);
        b.scroll_by(-50.0);
        assert_eq!(b.scroll, 0.0);
        b.scroll_by(1_000_000.0);
        assert_eq!(b.scroll, b.max_scroll);
        assert!(b.max_scroll > 0.0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
