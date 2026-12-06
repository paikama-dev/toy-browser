//! The browser: the current page, the history, the scroll position, and the address bar.
//!
//! ```text
//! mouse and keys (app.rs) --> Browser --> Page (DOM, style, layout)
//!                                     --> History, AddressBar, scroll
//!                             Browser::render --> Canvas (page, then chrome on top)
//! ```
//!
//! The browser is the "shell" around the page. A page holds one document. The shell holds
//! what stays when the document changes: the history, the address bar, and the window size.
//!
//! This module has no window code. The window (`app.rs`) turns mouse and keyboard
//! events into calls such as `click`, `scroll_by`, and `back`. Then `--screenshot`
//! and the tests can use the browser without a window.
//!
//! Loading a page blocks: the window does not respond until the page is ready.
//! Real browsers load pages on other threads, and show the page while it loads.
//!
//! Navigation: a link click or the address bar loads a new page and adds a history entry.
//! Back, forward, and reload load a page in the current entry, so the history does not grow.
//!
//! Scrolling: the page is taller than the window, so the window shows one part of it. That
//! visible part is the "viewport". The scroll value is the page y that shows at the top of
//! the viewport.
//!
//! Fragment navigation: a link to "#section" on the same page does not load anything. It
//! scrolls to the element with `id="section"`.
//!
//! Error pages: if a page does not load, the browser shows a page with the error message,
//! so the user always sees a page and can go back.

use crate::canvas::{Canvas, Fonts};
use crate::chrome::{self, AddressBar, ChromeState, Hit};
use crate::css::Stylesheet;
use crate::history::History;
use crate::page::Page;
use crate::paint;
use crate::style;
use crate::url::Url;

/// What is under the mouse pointer. The window uses it to choose the pointer shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hover {
    /// No control and no link: the arrow pointer.
    Nothing,
    /// A link or a button: a hand pointer.
    Clickable,
    /// The address bar: a text pointer.
    Text,
}

/// The browser shell: one window with one page.
pub struct Browser {
    /// The loaded fonts. Layout measures text with them, and paint draws text with them.
    fonts: Fonts,
    /// The default stylesheet. It is parsed one time and used for each page.
    user_agent: Stylesheet,
    /// The page that the window shows now.
    page: Page,
    /// The visited URLs, for back and forward.
    history: History,
    /// The address field in the chrome. The window sends typed keys to it.
    pub address: AddressBar,
    /// How far the page is scrolled, in CSS pixels from its top.
    scroll: f32,
    /// The largest scroll value: page height less viewport height. Updated on each render.
    max_scroll: f32,
    /// The viewport size in CSS pixels, from the last render.
    viewport: (f32, f32),
    /// The pixels of the last frame. A new frame of the same size uses them again.
    canvas: Canvas,
    /// A fragment ("#section") to scroll to at the next render. The scroll position comes
    /// from the layout, and the layout needs the viewport width of a render.
    pending_fragment: Option<String>,
}

impl Browser {
    /// Starts the browser and loads `url`.
    ///
    /// If `url` does not load, the browser starts with an error page.
    pub fn new(fonts: Fonts, url: &Url) -> Browser {
        let user_agent = style::user_agent_stylesheet();
        let page = load(url, &user_agent);
        // The viewport is unknown until the first render. `f32::MAX` lets `scroll_by` work
        // before then; `render` clamps the scroll to the real maximum.
        let mut browser = Browser {
            fonts,
            user_agent,
            page,
            history: History::default(),
            address: AddressBar::default(),
            scroll: 0.0,
            max_scroll: f32::MAX,
            viewport: (0.0, 0.0),
            pending_fragment: None,
            canvas: Canvas::new(0, 0),
        };
        // The first history entry is the final URL, after redirects.
        browser.history.visit(browser.page.url.clone());
        browser.shown();
        browser
    }

    /// The title of the current page. The window shows it in its title bar.
    pub fn title(&self) -> &str {
        &self.page.title
    }

    /// Loads `url` as a new history entry.
    ///
    /// Add the entry first, then load. `show` then replaces the entry URL with the URL
    /// after redirects.
    pub fn navigate(&mut self, url: &Url) {
        self.history.visit(url.clone());
        self.show(url);
    }

    /// Loads `url` in the current history entry. Back, forward, and reload use this.
    fn show(&mut self, url: &Url) {
        // The new page replaces the old one. The old DOM, style tree, and layout are freed.
        self.page = load(url, &self.user_agent);
        // After redirects, the page URL can be different from the requested URL.
        self.history.replace_current(self.page.url.clone());
        self.shown();
    }

    /// Resets the view for a new page.
    ///
    /// The page starts at its top, unless its URL has a fragment. The address bar shows
    /// the new URL and loses its focus.
    fn shown(&mut self) {
        self.scroll = 0.0;
        self.max_scroll = f32::MAX;
        self.pending_fragment = self.page.url.fragment.clone();
        self.address.show(&self.page.url.to_string());
    }

    /// Goes to the previous history entry, if there is one (the back button).
    pub fn back(&mut self) {
        if let Some(url) = self.history.back() {
            self.show(&url);
        }
    }

    /// Goes to the next history entry, if there is one (the forward button).
    pub fn forward(&mut self) {
        if let Some(url) = self.history.forward() {
            self.show(&url);
        }
    }

    /// Loads the current page again from the network. The history does not change.
    pub fn reload(&mut self) {
        let url = self.page.url.clone();
        self.show(&url);
    }

    /// Loads the URL in the address bar (the Enter key).
    ///
    /// If the text is not a valid URL, the page does not change and the field keeps focus.
    pub fn submit_address(&mut self) {
        let text = self.address.url_text();
        match Url::parse(&text) {
            Ok(url) => self.navigate(&url),
            Err(e) => {
                eprintln!("error: {e}");
                // Keep the text, so the user can correct it.
                self.address.focus();
            }
        }
    }

    /// Stops editing and shows the page URL again (the Escape key).
    pub fn cancel_address(&mut self) {
        self.address.show(&self.page.url.to_string());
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

    /// Handles a click at `(x, y)` in window CSS pixels.
    ///
    /// First the chrome finds what is under the point. For a point on the page, the layout
    /// finds the link under it.
    pub fn click(&mut self, x: f32, y: f32) {
        match chrome::hit(x, y, self.viewport.0) {
            Hit::Back => self.back(),
            Hit::Forward => self.forward(),
            Hit::Address => self.address.focus(),
            Hit::Bar => {}
            Hit::Page => {
                // A click outside the address field ends the edit, as in other browsers.
                if self.address.focused {
                    self.cancel_address();
                }
                // `to_string` ends the borrow of the layout, so `navigate` can replace the page.
                if let Some(href) = self.link_at(x, y).map(str::to_string) {
                    // `href` can be relative ("next.html"). Resolve it against the page URL.
                    match self.page.url.join(&href) {
                        // A link to a part of this page ("#section") only scrolls.
                        Ok(url) if url.fragment.is_some() && url.same_document(&self.page.url) => {
                            self.pending_fragment = url.fragment;
                        }
                        Ok(url) => self.navigate(&url),
                        Err(e) => eprintln!("cannot follow link {href:?}: {e}"),
                    }
                }
            }
        }
    }

    /// Returns what is at `(x, y)` in window CSS pixels.
    ///
    /// The window calls this on each mouse move. The cached layout keeps it fast.
    pub fn hover(&mut self, x: f32, y: f32) -> Hover {
        match chrome::hit(x, y, self.viewport.0) {
            Hit::Back | Hit::Forward => Hover::Clickable,
            Hit::Address => Hover::Text,
            Hit::Bar => Hover::Nothing,
            Hit::Page if self.link_at(x, y).is_some() => Hover::Clickable,
            Hit::Page => Hover::Nothing,
        }
    }

    /// Returns the link at `(x, y)` in window CSS pixels.
    fn link_at(&mut self, x: f32, y: f32) -> Option<&str> {
        // Convert window y to page y. The page starts below the chrome, and the scroll moves
        // it up. Example: with scroll 500, window y 50 is page y 50 - 40 + 500 = 510.
        let page_y = y - chrome::HEIGHT + self.scroll;
        let layout = self.page.layout(&mut self.fonts, self.viewport.0);
        layout.link_at(x, page_y)
    }

    /// Draws one frame: the page, then the chrome on top of it.
    /// `width` and `height` are in device pixels. `scale` is device pixels in one CSS pixel.
    ///
    /// A high-density screen has 2 device pixels for each CSS pixel. Layout works in CSS
    /// pixels, so a page has the same size on all screens. Paint multiplies by `scale`.
    pub fn render(&mut self, width: usize, height: usize, scale: f32) -> &Canvas {
        // The viewport is the window less the chrome bar, in CSS pixels.
        let viewport_width = width as f32 / scale;
        let viewport_height = (height as f32 / scale - chrome::HEIGHT).max(0.0);
        self.viewport = (viewport_width, viewport_height);

        // A page shorter than the viewport cannot scroll: its maximum scroll is 0.
        let layout = self.page.layout(&mut self.fonts, viewport_width);
        self.max_scroll = (layout.content.height - viewport_height).max(0.0);
        // Scroll to the element whose `id` is the fragment. An empty fragment or "top" is the
        // top of the page. If no element has the id, the scroll position does not change.
        if let Some(fragment) = self.pending_fragment.take() {
            // The fragment is percent-encoded in the URL: "#caf%C3%A9" is the id "café".
            let fragment = crate::url::decode(&fragment);
            if fragment.is_empty() || fragment.eq_ignore_ascii_case("top") {
                self.scroll = 0.0;
            } else if let Some(y) = layout.find_id(&fragment) {
                self.scroll = y;
            }
        }
        // A new width can make the page shorter, so the old scroll value can be too large.
        self.scroll = self.scroll.clamp(0.0, self.max_scroll);

        // Make a new canvas only when the window size changes.
        if (self.canvas.width, self.canvas.height) != (width, height) {
            self.canvas = Canvas::new(width, height);
        }
        let canvas = &mut self.canvas;
        // The last argument is the window y of the page top: below the chrome, moved up by the
        // scroll. Paint draws the page first, and the chrome covers the part above HEIGHT.
        paint::draw(
            canvas,
            &mut self.fonts,
            layout,
            scale,
            chrome::HEIGHT - self.scroll,
        );
        let state = ChromeState {
            address: &self.address,
            can_go_back: self.history.can_go_back(),
            can_go_forward: self.history.can_go_forward(),
        };
        chrome::draw(canvas, &mut self.fonts, scale, viewport_width, &state);
        canvas
    }
}

/// Loads a page. If it fails, returns a page that shows the error.
///
/// The error page keeps `url`, so the address bar and the history show the URL that failed.
fn load(url: &Url, user_agent: &Stylesheet) -> Page {
    Page::load(url, user_agent).unwrap_or_else(|e| Page::error(url.clone(), &e, user_agent))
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
        (Browser::new(Fonts::load().unwrap(), &url), dir)
    }

    // A click on a link loads the new page, and the back button and `forward` move through
    // the history. This checks hit testing, navigation, and history together.
    #[test]
    fn click_link_then_back_and_forward() {
        let (mut b, dir) = browser_for(
            "first.html",
            "<title>First</title><body style='margin:0'><a href='second.html'>go</a>",
        );
        std::fs::write(dir.join("second.html"), "<title>Second</title>").unwrap();
        b.render(800, 600, 1.0);

        // The link text is in the first line of the page, just below the chrome.
        assert_eq!(b.hover(5.0, chrome::HEIGHT + 5.0), Hover::Clickable);
        b.click(5.0, chrome::HEIGHT + 5.0);
        assert_eq!(b.title(), "Second");
        assert!(b.address.text.ends_with("second.html"));

        b.click(10.0, 10.0); // The back button.
        assert_eq!(b.title(), "First");
        b.forward();
        assert_eq!(b.title(), "Second");
        std::fs::remove_dir_all(dir).unwrap();
    }

    // A "#end" link on the same page scrolls, and does not add a history entry.
    #[test]
    fn fragment_link_scrolls_without_a_new_history_entry() {
        let html = format!(
            "<body style='margin:0'><a href='#end'>go</a>{}<p id=end>end</p><a href='#top'>top</a>",
            "<p>line</p>".repeat(200)
        );
        let (mut b, dir) = browser_for("fragment.html", &html);
        b.render(800, 600, 1.0);
        b.click(5.0, chrome::HEIGHT + 5.0);
        b.render(800, 600, 1.0);
        assert!(b.scroll > 0.0);
        assert!(!b.history.can_go_back());
        std::fs::remove_dir_all(dir).unwrap();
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

    // A URL that does not load gives an error page, not a crash or an empty window.
    #[test]
    fn missing_file_shows_error_page() {
        let url = Url::parse("file:///no/such/file.html").unwrap();
        let b = Browser::new(Fonts::load().unwrap(), &url);
        assert_eq!(b.title(), "Cannot load page");
    }
}
