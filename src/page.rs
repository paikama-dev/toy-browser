//! A loaded page: the full pipeline for one URL.
//!
//! ```text
//! URL -> fetch -> HTML parse -> DOM -> fetch stylesheets -> CSS parse -> style -> layout (cached)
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
//! Linked stylesheets: a `<link rel=stylesheet>` asks for a CSS file. The page fetches all
//! linked files, and joins them with the `<style>` elements in document order.
//!
//! Error pages: when a URL does not load, the browser still shows a page. The page is HTML
//! that this module makes, and it goes through the same pipeline as a real page.
//!
//! A real browser runs this pipeline step by step while the bytes arrive. It shows the page
//! before all files load, and it runs scripts that can change the DOM. This toy loads all
//! files first, then runs each stage one time.

use crate::canvas::Fonts;
use crate::css::{self, Stylesheet};
use crate::html::{self, Node, NodeKind};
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
    /// The page CSS: `<style>` elements and linked stylesheets.
    pub stylesheet: Stylesheet,
    /// The style tree. It does not change after the page loads.
    pub styled: StyledNode,
    /// The last layout, or `None` before the first call to `layout`.
    layout: Option<LayoutBox>,
}

impl Page {
    /// Fetches `url` and the stylesheets that it links to, and runs the pipeline.
    /// `user_agent` is the browser default stylesheet.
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
        let document = html::parse(&response.text());
        // `response.url` is the final URL after redirects. Relative links use it.
        Ok(Page::build(response.url, document, user_agent, true))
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
        // `fetch` is false: an error page must not start more network requests.
        Page::build(url, html::parse(&html), user_agent, false)
    }

    /// Runs the pipeline after HTML parsing. With `fetch` false, linked files are not loaded.
    fn build(url: Url, document: Node, user_agent: &Stylesheet, fetch: bool) -> Page {
        // All author CSS goes into one stylesheet. Its rule order is the source order.
        let stylesheet = css::parse(&author_css(&document, &url, fetch));
        eprintln!("CSS: {} rules", stylesheet.rules.len());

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

/// Returns the page CSS: the text of each `<style>` element and of each linked stylesheet,
/// in document order. Document order is important: for two rules with the same specificity,
/// the later rule wins.
///
/// `<link rel="stylesheet" href="site.css">` asks for a separate file. `href` is relative to
/// the page URL. A stylesheet for another medium (`media="print"`) is not used on a screen.
///
/// With `fetch` false, linked stylesheets are skipped. A stylesheet that does not load
/// (an error or a status other than 200) is skipped, and the page uses the other CSS.
fn author_css(document: &Node, base: &Url, fetch: bool) -> String {
    /// Where the CSS text of one `<style>` or `<link>` element comes from.
    enum Source {
        /// The text inside a `<style>` element.
        Inline(String),
        /// The index of the stylesheet in `urls`.
        Linked(usize),
    }

    let mut elements = Vec::new();
    document.find_all(&["style", "link"], &mut elements);
    // `sources` keeps the document order. `urls` holds only the linked files, for the fetch.
    let mut sources = Vec::new();
    let mut urls = Vec::new();
    for node in elements {
        let NodeKind::Element(e) = &node.kind else {
            continue;
        };
        if e.tag == "style" {
            sources.push(Source::Inline(node.text_content()));
            continue;
        }
        // `rel` is a list of words separated by spaces, for example "stylesheet" or
        // "alternate stylesheet". An alternate stylesheet is off until the user picks it.
        // Other values, for example "icon", are not CSS.
        let is_stylesheet = e.attr("rel").is_some_and(|rel| {
            rel.split_ascii_whitespace()
                .any(|r| r.eq_ignore_ascii_case("stylesheet"))
                && !rel.to_ascii_lowercase().contains("alternate")
        });
        // `media` names the output devices for the stylesheet, for example "screen" or "print".
        // No `media` attribute means all devices. This check only looks for the words "all" and
        // "screen". It does not read media features, for example `(min-width: 600px)`.
        let for_screen = e.attr("media").is_none_or(|m| {
            let m = m.to_ascii_lowercase();
            m.contains("all") || m.contains("screen") || m.trim().is_empty()
        });
        if is_stylesheet
            && for_screen
            && fetch
            && let Some(href) = e.attr("href")
        {
            // Resolve the relative `href` against the page URL: "site.css" on
            // "http://a.com/x/page.html" gives "http://a.com/x/site.css".
            match base.join(href) {
                Ok(url) => {
                    sources.push(Source::Linked(urls.len()));
                    urls.push(url);
                }
                Err(err) => eprintln!("stylesheet {href:?}: {err}"),
            }
        }
    }

    // Fetch all linked stylesheets at the same time.
    // `parallel_map` returns the results in the order of `urls`, so the indexes stay correct.
    let responses = net::parallel_map(&urls, net::fetch);

    // Join the CSS texts in document order. A failed stylesheet adds nothing.
    let mut parts = Vec::new();
    for source in sources {
        match source {
            Source::Inline(text) => parts.push(text),
            Source::Linked(i) => match &responses[i] {
                Ok(r) if r.status == 200 => {
                    eprintln!("CSS {}: {} bytes", urls[i], r.bytes.len());
                    parts.push(r.text().into_owned());
                }
                // A 404 page is HTML, not CSS. Do not parse it as CSS.
                Ok(r) => eprintln!("CSS {}: status {}", urls[i], r.status),
                Err(err) => eprintln!("CSS {}: {err}", urls[i]),
            },
        }
    }
    parts.join("\n")
}

/// Replaces the characters that have a meaning in HTML, so text shows as text.
///
/// `&` must be first. Otherwise the `&` of "&lt;" would change again into "&amp;lt;".
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    // Linked and inline CSS join in document order, and print and icon links are skipped.
    // A wrong order changes which rule wins on a tie.
    #[test]
    fn linked_and_inline_css_in_document_order() {
        let dir = std::env::temp_dir().join(format!("toy-browser-{}-css", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.css"), "p { color: red }").unwrap();
        std::fs::write(dir.join("print.css"), "p { color: green }").unwrap();
        std::fs::write(
            dir.join("page.html"),
            "<style>h1 { color: blue }</style>\
             <link rel=stylesheet href=a.css>\
             <link rel=stylesheet href=print.css media=print>\
             <link rel=icon href=a.css>\
             <style>em { color: gray }</style>",
        )
        .unwrap();
        let url = Url::parse(&format!("file://{}", dir.join("page.html").display())).unwrap();
        let page = Page::load(&url, &style::user_agent_stylesheet()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();

        let selectors: Vec<String> = page
            .stylesheet
            .rules
            .iter()
            .map(|r| r.selectors[0].to_string())
            .collect();
        // The print stylesheet and the icon link are not used.
        assert_eq!(selectors, vec!["h1", "p", "em"]);
    }
}
