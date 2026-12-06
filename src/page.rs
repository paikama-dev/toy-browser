//! A loaded page: the full pipeline for one URL.
//!
//! ```text
//! URL -> fetch -> HTML parse -> DOM -> fetch stylesheets -> CSS parse -> style
//!     -> fetch and decode images -> layout (cached)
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
//! Images: the page fetches and decodes the image of each shown `<img>` before layout, so
//! layout knows the size of each image.
//!
//! Error pages: when a URL does not load, the browser still shows a page. The page is HTML
//! that this module makes, and it goes through the same pipeline as a real page.
//!
//! A real browser runs this pipeline step by step while the bytes arrive. It shows the page
//! before all files load, and it runs scripts that can change the DOM. This toy loads all
//! files first, then runs each stage one time.

use std::collections::HashMap;
use std::rc::Rc;

use crate::canvas::Fonts;
use crate::css::{self, Stylesheet};
use crate::html::{self, Node, NodeKind};
use crate::images::Image;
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
        let mut styled = style::style_tree(
            &document,
            &[
                (Origin::UserAgent, user_agent),
                (Origin::Author, &stylesheet),
            ],
        );
        // Images load after styling, because only the style tree knows which images show.
        if fetch {
            load_images(&mut styled, &url);
        }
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
/// the page URL. A stylesheet whose `media` does not match the window (`media="print"`) is not
/// used.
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
        // A missing `media` attribute means "all". The query uses the start width of the
        // window, because the page styles itself one time.
        if !e
            .attr("media")
            .is_none_or(|m| style::media_matches(m, crate::app::WINDOW_WIDTH as f32))
        {
            continue;
        }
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
        if is_stylesheet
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

/// Fetches and decodes the image of each `<img>` element in the style tree, and puts it on the node.
///
/// Only shown images are loaded: an `<img>` with `display: none` is not in the style tree.
/// The fetches and the decoding run on a few threads at the same time.
///
/// An image that does not load stays `None` on its node. Layout then shows the `alt` text.
fn load_images(styled: &mut StyledNode, base: &Url) {
    /// Returns the absolute URL of the image of `node`, or `None` if `node` is not an
    /// `<img>` with a `src` that resolves.
    fn image_url(node: &StyledNode, base: &Url) -> Option<Url> {
        if node.node.tag() != Some("img") {
            return None;
        }
        base.join(node.node.attr("src")?).ok()
    }
    /// Adds the image URLs of `node` and its subtree to `out`. Each URL is added one time,
    /// so a page that shows one image ten times fetches it one time.
    fn sources(node: &StyledNode, base: &Url, out: &mut Vec<Url>) {
        if let Some(url) = image_url(node, base)
            && !out.contains(&url)
        {
            out.push(url);
        }
        for child in &node.children {
            sources(child, base, out);
        }
    }
    /// Puts the decoded image from `images` on each `<img>` node of the subtree.
    /// `Rc` lets nodes with the same URL share one decoded image.
    fn attach(node: &mut StyledNode, base: &Url, images: &HashMap<Url, Rc<Image>>) {
        if let Some(url) = image_url(node, base) {
            node.image = images.get(&url).cloned();
        }
        for child in &mut node.children {
            attach(child, base, images);
        }
    }

    // First collect the URLs, then fetch them in parallel, then attach the results. The
    // tree cannot be borrowed as mutable by several threads, so the steps are separate.
    let mut urls = Vec::new();
    sources(styled, base, &mut urls);
    if urls.is_empty() {
        return;
    }
    let decoded: Vec<Result<Image, String>> = net::parallel_map(&urls, |url| {
        let response = net::fetch(url)?;
        if response.status != 200 {
            return Err(format!("status {}", response.status));
        }
        // Decoding turns the compressed file bytes (PNG, JPEG) into pixels.
        Image::decode(&response.bytes)
    });

    let mut images = HashMap::new();
    for (url, result) in urls.into_iter().zip(decoded) {
        match result {
            Ok(image) => {
                images.insert(url, Rc::new(image));
            }
            Err(e) => eprintln!("image {url}: {e}"),
        }
    }
    eprintln!("images: {} loaded", images.len());
    attach(styled, base, &images);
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

    /// Loads `html` from a new folder that also holds `pic.png` (40x20 pixels).
    /// Returns the image rectangles and the text of all lines, laid out 800px wide.
    fn image_layout(name: &str, html: &str) -> (Vec<crate::layout::ImageFragment>, Vec<String>) {
        let dir = std::env::temp_dir().join(format!("toy-browser-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pic.png"), crate::images::tests::png_bytes(40, 20)).unwrap();
        std::fs::write(dir.join("page.html"), html).unwrap();
        let url = Url::parse(&format!("file://{}", dir.join("page.html").display())).unwrap();
        let mut page = Page::load(&url, &style::user_agent_stylesheet()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();

        let mut fonts = Fonts::load().unwrap();
        let layout = page.layout(&mut fonts, 800.0).clone();
        /// Collects the images and the text fragments of `b` and its subtree.
        fn walk(
            b: &LayoutBox,
            images: &mut Vec<crate::layout::ImageFragment>,
            text: &mut Vec<String>,
        ) {
            for line in &b.lines {
                images.extend(line.images.iter().cloned());
                text.extend(line.fragments.iter().map(|f| f.text.clone()));
            }
            for child in &b.children {
                walk(child, images, text);
            }
        }
        let (mut images, mut text) = (Vec::new(), Vec::new());
        walk(&layout, &mut images, &mut text);
        (images, text)
    }

    // Images get their natural size, attribute sizes, CSS sizes, and `max-width`, and keep
    // their shape when only one side is given.
    #[test]
    fn image_sizes() {
        let html = "<body style='margin:0'><img src=pic.png> <img src=pic.png width=80> \
                    <img src=pic.png style='height: 10px'> <div style='width: 100px'>\
                    <img src=pic.png width=200 style='max-width: 50%'></div>";
        let (images, _) = image_layout("sizes", html);
        let sizes: Vec<(f32, f32)> = images
            .iter()
            .map(|i| (i.rect.width, i.rect.height))
            .collect();
        // Natural size; width attribute (height keeps the shape); CSS height; max-width 50% of 100px.
        assert_eq!(
            sizes,
            vec![(40.0, 20.0), (80.0, 40.0), (20.0, 10.0), (50.0, 25.0)]
        );
        // Images in one line sit on one baseline: their bottoms line up.
        let bottom = |i: &crate::layout::ImageFragment| i.rect.y + i.rect.height;
        assert_eq!(bottom(&images[0]), bottom(&images[1]));
    }

    // A missing image shows its `alt` text, and an image inside `<a>` carries the link.
    #[test]
    fn missing_image_shows_alt_text_and_image_links_work() {
        let html = "<img src=missing.png alt='No picture'><a href=next.html><img src=pic.png></a>";
        let (images, text) = image_layout("alt", html);
        assert_eq!(text, vec!["No picture"]);
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].link.as_deref(), Some("next.html"));
    }

    // A `width=100%` image in a cell does not make its column take the full table width.
    #[test]
    fn percent_image_in_cell_does_not_take_the_table() {
        let html = "<table width=600><tr><td><img src=pic.png width=100% height=1></td>\
                    <td>long text here and more words</td></tr></table>";
        let (images, text) = image_layout("cellimg", html);
        // The text column gets its max-content width, so the text stays in one line.
        assert_eq!(text, vec!["long text here and more words"]);
        assert!(images[0].rect.width < 300.0);
    }
}
