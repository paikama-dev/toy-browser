//! A toy web browser, made to learn how browsers work.
//!
//! Pipeline (stages are added one at a time):
//! URL -> fetch -> HTML parse -> DOM -> CSS parse -> style -> layout -> paint -> pixels
//!
//! ```text
//! "https://example.com"                         a string that the user types
//!    -> url::Url                                scheme, host, port, path
//!    -> net::fetch                              the bytes of the page (HTTP response body)
//!    -> html parse -> DOM tree                  elements and text nodes
//!    -> css parse -> style -> styled tree       each node with its computed CSS values
//!    -> layout -> layout tree                   a position and a size for each box
//!    -> paint -> display list                   "fill this rectangle", "draw this text"
//!    -> canvas -> pixels                        a grid of 0x00RRGGBB colors
//!    -> app (window) or screenshot (PNG file)
//! ```
//!
//! Done: fetch (http, https, file), HTML parse to a DOM tree, CSS parse of `<style>` blocks.
//! The window shows the visible text.
//!
//! A real browser has the same stages. It also runs JavaScript, which can change the DOM
//! at any time, so it runs style, layout, and paint again after each change. It uses
//! many processes for security and the GPU for drawing. This toy has no JavaScript.
//!
//! Usage: `browser [--dump-dom] [--dump-css] [URL]`
//! - `--dump-dom` prints the DOM tree and does not open a window.
//! - `--dump-css` prints the parsed CSS rules and does not open a window.
//! - Without an option, the browser opens a window that shows the visible text of the page.
//! - Log lines (request, redirects, status, headers, CSS rule count) go to stderr. The dumps
//!   go to stdout.

mod app;
mod canvas;
mod css;
mod html;
mod net;
mod url;

use winit::event_loop::EventLoop;

/// The page that the browser loads when the command line gives no URL.
const DEFAULT_URL: &str = "https://example.com";
/// The font file for all text. Arial is part of macOS.
const FONT_PATH: &str = "/System/Library/Fonts/Supplemental/Arial.ttf";

/// Runs the browser. On an error, prints the message to stderr and exits with status 1.
/// A status that is not 0 tells a shell script that the command failed.
fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

/// Reads the command line, loads the URL, and does one of two things: prints dumps, or opens a
/// window. Returns `Err` for a bad option, a bad URL, a missing font, a failed load, or a window
/// error.
fn run() -> Result<(), String> {
    let mut dump_dom = false;
    let mut dump_css = false;
    let mut input = None;
    // Read the options. `skip(1)` drops the program name. A word that does not start with "--"
    // is the URL.
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--dump-dom" => dump_dom = true,
            "--dump-css" => dump_css = true,
            flag if flag.starts_with("--") => return Err(format!("unknown option: {flag}")),
            _ => input = Some(arg),
        }
    }
    let url = url::Url::parse(input.as_deref().unwrap_or(DEFAULT_URL))?;

    // Log lines go to stderr, so stdout holds only the dumps. Show the URL before the load
    // starts. Then a slow server does not look like a program that stopped.
    eprintln!("GET {url}");
    // Connect to the server, send the request, and read the full response.
    let response = net::fetch(&url)?;
    // The status code and the reason text, for example "200 OK".
    eprintln!("{} {}", response.status, response.reason);
    // A `HashMap` has no fixed order. Sort the header names, so each run prints the
    // headers in the same order.
    let mut names: Vec<_> = response.headers.keys().collect();
    names.sort();
    for name in names {
        eprintln!("{name}: {}", response.headers[name]);
    }

    // Parse the HTML text into a DOM tree. The parser never fails: each text gives a tree.
    let document = html::parse(&response.text());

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

    // Dump mode: print the output of each requested stage as text, and do not open a window.
    if dump_dom {
        print!("{}", document.dump());
    }
    if dump_css {
        print!("{stylesheet}");
    }
    if dump_dom || dump_css {
        return Ok(());
    }

    // The window title is the text of `<title>`. A page without a title shows its URL.
    let title = document.title().unwrap_or_else(|| response.url.to_string());
    // Load the font first. Then a missing font file gives an error before the window opens.
    let font = canvas::Font::load(FONT_PATH)?;
    // Window mode: hand control to the winit event loop. `run_app` returns only when the
    // window closes. Until then, winit calls the methods of `app` for each event.
    let mut app = app::App::new(title, document.visible_text(), font);

    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    event_loop.run_app(&mut app).map_err(|e| e.to_string())
}
