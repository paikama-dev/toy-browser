//! A loaded page: the full pipeline for one URL.
//!
//! ```text
//! URL -> fetch -> HTML parse -> DOM -> CSS parse -> style -> layout (cached)
//! ```
//!
//! A page owns all its data, so the browser can keep it and replace it when the user
//! goes to another page. Layout depends on the window width, so the page keeps the last
//! layout and makes a new one only when the width changes.
//!
//! The page owns the DOM (the parsed HTML), the author stylesheet, the style tree, and the
//! cached layout. It does not own the window, the scroll position, or the history: those
//! belong to the browser shell (`browser.rs`), and they stay when the page changes.
//!
//! Error pages: when a URL does not load, the browser still shows a page. The page is HTML
//! that this module makes, and it goes through the same pipeline as a real page.
//!
//! A real browser runs this pipeline step by step while the bytes arrive. It shows the page
//! before all files load, and it runs scripts that can change the DOM. This toy loads the
//! full page first, then runs each stage one time.

use crate::canvas::Fonts;
use crate::css::{self, Stylesheet};
use crate::html::{self, Node};
use crate::layout::{LayoutBox, layout_document};
use crate::net;
use crate::style::{self, Origin, StyledNode};
use crate::url::Url;

/// One loaded document and the results of each pipeline stage.
pub struct Page {
    /// The URL after redirects.
    pub url: Url,
    /// The text of `<title>`, or the URL if the page has no title. The window shows it.
    pub title: String,
    /// The DOM: the tree that the HTML parser made.
    pub document: Node,
    /// The page CSS: the text of all `<style>` elements.
    pub stylesheet: Stylesheet,
    /// The style tree. It does not change after the page loads.
    pub styled: StyledNode,
    /// The last layout, or `None` before the first call to `layout`.
    layout: Option<LayoutBox>,
}

impl Page {
    /// Fetches `url` and runs the pipeline. `user_agent` is the browser default stylesheet.
    ///
    /// Returns an error message if the fetch of `url` fails, for example for a host that
    /// does not exist. A page with an HTTP error status (404) still loads: it is HTML too.
    pub fn load(url: &Url, user_agent: &Stylesheet) -> Result<Page, String> {
        eprintln!("GET {url}");
        let response = net::fetch(url)?;
        // Log the status line and the headers in name order, so the output is the same
        // on each run. A `HashMap` gives its keys in a random order.
        eprintln!("{} {}", response.status, response.reason);
        let mut names: Vec<_> = response.headers.keys().collect();
        names.sort();
        for name in names {
            eprintln!("{name}: {}", response.headers[name]);
        }
        // Decode the body as UTF-8 text. Bytes that are not valid UTF-8 become U+FFFD.
        let html = response.text().into_owned();
        // `response.url` is the final URL after redirects. Relative links use it.
        Ok(Page::from_html(response.url, &html, user_agent))
    }

    /// Makes a page that shows an error message, for a URL that did not load.
    ///
    /// The address bar keeps `url`, so the user can see and correct it.
    pub fn error(url: Url, message: &str, user_agent: &Stylesheet) -> Page {
        eprintln!("error: {message}");
        // Escape the URL and the message: they can contain `<`, which would start a tag.
        let html = format!(
            "<title>Cannot load page</title>\
             <h1>Cannot load page</h1><p>{}</p><p>{}</p>",
            escape(&url.to_string()),
            escape(message)
        );
        // The error page goes through the same pipeline as a fetched page.
        Page::from_html(url, &html, user_agent)
    }

    /// Parses `html_text` and its `<style>` elements, and makes the style tree. `url` is the
    /// address of the page, after redirects.
    ///
    /// `load` uses this for a fetched page, and `error` uses it for an error page.
    pub fn from_html(url: Url, html_text: &str, user_agent: &Stylesheet) -> Page {
        // Parse the HTML text into a DOM tree. The parser never fails: each text gives a tree.
        let document = html::parse(html_text);

        // Join the text of all <style> elements, in document order, and parse it as one stylesheet.
        let mut style_elements = Vec::new();
        document.find_all("style", &mut style_elements);
        let css_source = style_elements
            .iter()
            .map(|n| n.text_content())
            .collect::<Vec<_>>()
            .join("\n");
        // The parser drops the rules and the declarations that are not valid. It never fails.
        let stylesheet = css::parse(&css_source);
        // Log the number of rules, so the reader can see how much of the page CSS the parser read.
        eprintln!(
            "CSS: {} rules from {} <style> elements",
            stylesheet.rules.len(),
            style_elements.len()
        );

        // The user-agent stylesheet comes first, so the author stylesheet wins on a tie.
        let styled = style::style_tree(
            &document,
            &[
                (Origin::UserAgent, user_agent),
                (Origin::Author, &stylesheet),
            ],
        );
        // The window title is the text of `<title>`. A page without a title shows its URL.
        let title = document.title().unwrap_or_else(|| url.to_string());
        Page {
            url,
            title,
            document,
            stylesheet,
            styled,
            layout: None,
        }
    }

    /// Returns the layout for a viewport `width` CSS pixels wide.
    ///
    /// Layout is the slowest stage, and the browser asks for it on each frame and each mouse
    /// move. So the page keeps the last layout, and makes a new one only for a new width.
    pub fn layout(&mut self, fonts: &mut Fonts, width: f32) -> &LayoutBox {
        // The cache is stale if there is no layout, or if the width is different.
        let stale = self
            .layout
            .as_ref()
            .is_none_or(|layout| layout.content.width != width);
        if stale {
            self.layout = Some(layout_document(&self.styled, fonts, width));
        }
        self.layout.as_ref().expect("the layout was made above")
    }
}

/// Replaces the characters that have a meaning in HTML, so text shows as text.
///
/// `&` must be first. Otherwise the `&` of "&lt;" would change again into "&amp;lt;".
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
