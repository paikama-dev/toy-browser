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
//! Done: fetch (http, https, file), HTML parse to a DOM tree, CSS parse of `<style>` blocks,
//! screenshots to PNG files, style (matching, cascade, inheritance, computed values), layout
//! (block and inline), paint (display list: backgrounds, borders, colored text, underlines).
//!
//! A real browser has the same stages. It also runs JavaScript, which can change the DOM
//! at any time, so it runs style, layout, and paint again after each change. It uses
//! many processes for security and the GPU for drawing. This toy has no JavaScript.
//!
//! Usage: `browser [--dump-dom] [--dump-css] [--dump-style] [--dump-layout] [--dump-paint]
//! [--screenshot PATH] [URL]`
//! - `--dump-dom` prints the DOM tree and does not open a window.
//! - `--dump-css` prints the parsed CSS rules and does not open a window.
//! - `--dump-style` prints the style tree and does not open a window.
//! - `--dump-layout` prints the layout tree for a 1024px wide window and does not open a window.
//! - `--dump-paint` prints the display list for a 1024px wide window and does not open a window.
//! - `--screenshot PATH` renders one frame to a PNG file and does not open a window.
//! - Without an option, the browser opens a window that shows the page.
//! - Log lines (request, redirects, status, headers, CSS rule count) go to stderr. The dumps
//!   go to stdout.

mod app;
mod canvas;
mod css;
mod html;
mod layout;
mod net;
mod paint;
mod screenshot;
mod style;
mod url;

use winit::event_loop::EventLoop;

/// The page that the browser loads when the command line gives no URL.
const DEFAULT_URL: &str = "https://example.com";
/// Scale factor for `--screenshot`. 2 is the scale of a Retina display.
/// One CSS pixel becomes 2 by 2 pixels in the PNG file, so text looks sharp.
const SCREENSHOT_SCALE: f32 = 2.0;

/// Runs the browser. On an error, prints the message to stderr and exits with status 1.
/// A status that is not 0 tells a shell script that the command failed.
fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

/// Reads the command line, loads the URL, and does one of three things: prints dumps,
/// writes a screenshot, or opens a window. Returns `Err` for a bad option, a bad URL,
/// a missing font, a failed load, or a window error.
fn run() -> Result<(), String> {
    let mut dump_dom = false;
    let mut dump_css = false;
    let mut dump_style = false;
    let mut dump_layout = false;
    let mut dump_paint = false;
    let mut screenshot_path = None;
    let mut input = None;
    // Read the options. `skip(1)` drops the program name. An option that takes a value
    // reads it with `args.next()`. A word that does not start with "--" is the URL.
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dump-dom" => dump_dom = true,
            "--dump-css" => dump_css = true,
            "--dump-style" => dump_style = true,
            "--dump-layout" => dump_layout = true,
            "--dump-paint" => dump_paint = true,
            "--screenshot" => {
                screenshot_path = Some(args.next().ok_or("--screenshot needs a file path")?);
            }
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

    // The user agent stylesheet holds the default styles of the browser, for example
    // `display: block` for `<div>` and a large font for `<h1>`.
    let user_agent = style::user_agent_stylesheet();
    // Match, cascade, and compute the style of each node. Each stylesheet has an origin. The
    // cascade sorts by origin before source order, so a page rule wins over a browser default.
    let styled = style::style_tree(
        &document,
        &[
            (style::Origin::UserAgent, &user_agent),
            (style::Origin::Author, &stylesheet),
        ],
    );

    if dump_dom {
        print!("{}", document.dump());
    }
    if dump_css {
        print!("{stylesheet}");
    }
    if dump_style {
        print!("{}", styled.dump());
    }
    // Layout needs the fonts to measure text, so load them before any layout.
    let mut fonts = canvas::Fonts::load()?;
    if dump_layout || dump_paint {
        // Layout depends on the viewport width, so the dump uses the default window width.
        let layout = layout::layout_document(&styled, &mut fonts, app::WINDOW_WIDTH as f32);
        if dump_layout {
            print!("{}", layout.dump());
        }
        if dump_paint {
            for command in paint::build_display_list(&layout) {
                println!("{command}");
            }
        }
    }
    // A dump does not open a window, so the program stops after the dumps.
    if dump_dom || dump_css || dump_style || dump_layout || dump_paint {
        return Ok(());
    }

    // Screenshot mode: render one frame into memory and save it as a PNG file.
    // There is no window, so this works in tests and on a machine with no display.
    if let Some(path) = screenshot_path {
        // Lay out the page for the default window width, as the window does.
        let layout = layout::layout_document(&styled, &mut fonts, app::WINDOW_WIDTH as f32);
        // The canvas size is in device pixels: the window size in CSS pixels times the scale.
        let width = (app::WINDOW_WIDTH as f32 * SCREENSHOT_SCALE) as usize;
        let height = (app::WINDOW_HEIGHT as f32 * SCREENSHOT_SCALE) as usize;
        let canvas = app::render(&mut fonts, &layout, width, height, SCREENSHOT_SCALE);
        screenshot::save_png(&canvas, &path)?;
        eprintln!("saved {width}x{height} screenshot to {path}");
        return Ok(());
    }

    // The window title is the text of `<title>`. A page without a title shows its URL.
    let title = document.title().unwrap_or_else(|| response.url.to_string());
    // Window mode: hand control to the winit event loop. `run_app` returns only when the
    // window closes. Until then, winit calls the methods of `app` for each event.
    let mut app = app::App::new(title, &styled, fonts);

    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    event_loop.run_app(&mut app).map_err(|e| e.to_string())
}
