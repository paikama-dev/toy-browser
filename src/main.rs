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
//! Done: fetch (http, https, file), HTML parse to a DOM tree, CSS parse of `<style>` blocks and
//! linked stylesheets, screenshots to PNG files, style (media queries, matching, presentational
//! attributes, cascade, inheritance, computed values), layout (block, inline, and tables), paint
//! (display list: backgrounds, borders, colored text, underlines, images), interaction
//! (scrolling, address bar, links, back and forward, scroll to a `#fragment`).
//!
//! A real browser has the same stages. It also runs JavaScript, which can change the DOM
//! at any time, so it runs style, layout, and paint again after each change. It uses
//! many processes for security and the GPU for drawing. This toy has no JavaScript.
//!
//! Usage: `browser [--dump-dom] [--dump-css] [--dump-style] [--dump-layout] [--dump-paint]
//! [--screenshot PATH] [--scroll PIXELS] [URL]`
//! - `--dump-dom` prints the DOM tree and does not open a window.
//! - `--dump-css` prints the parsed CSS rules and does not open a window.
//! - `--dump-style` prints the style tree and does not open a window.
//! - `--dump-layout` prints the layout tree for a 1024px wide window and does not open a window.
//! - `--dump-paint` prints the display list for a 1024px wide window and does not open a window.
//! - `--screenshot PATH` renders one frame (with the address bar) to a PNG file and does not
//!   open a window. `--scroll PIXELS` scrolls the page down first.
//! - Without an option, the browser opens a window that shows the page.
//! - Log lines (request, redirects, status, headers, CSS rule count, stylesheet and image
//!   loads) go to stderr. The dumps go to stdout.

mod app;
mod browser;
mod canvas;
mod chrome;
mod css;
mod history;
mod html;
mod images;
mod layout;
mod net;
mod page;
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
    let mut scroll = 0.0;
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
            "--scroll" => {
                let value = args.next().ok_or("--scroll needs a number of pixels")?;
                scroll = value
                    .parse::<f32>()
                    .map_err(|_| format!("--scroll value is not a number: {value}"))?;
            }
            flag if flag.starts_with("--") => return Err(format!("unknown option: {flag}")),
            _ => input = Some(arg),
        }
    }
    let url = url::Url::parse(input.as_deref().unwrap_or(DEFAULT_URL))?;
    // Layout needs the fonts to measure text, so load them before any layout.
    let mut fonts = canvas::Fonts::load()?;

    // Dump mode: run the stages up to the requested one, and print the result as text.
    // This shows the output of each stage without a window.
    if dump_dom || dump_css || dump_style || dump_layout || dump_paint {
        // The user agent stylesheet holds the default styles of the browser, for example
        // `display: block` for `<div>` and a large font for `<h1>`.
        let user_agent = style::user_agent_stylesheet();
        let mut page = page::Page::load(&url, &user_agent)?;
        if dump_dom {
            print!("{}", page.document.dump());
        }
        if dump_css {
            print!("{}", page.stylesheet);
        }
        if dump_style {
            print!("{}", page.styled.dump());
        }
        // Layout depends on the viewport width, so the dump uses the default window width.
        let layout = page.layout(&mut fonts, app::WINDOW_WIDTH as f32);
        if dump_layout {
            print!("{}", layout.dump());
        }
        if dump_paint {
            for command in paint::build_display_list(layout) {
                println!("{command}");
            }
        }
        return Ok(());
    }

    let mut browser = browser::Browser::new(fonts, &url);

    // Screenshot mode: render one frame into memory and save it as a PNG file.
    // There is no window, so this works in tests and on a machine with no display.
    if let Some(path) = screenshot_path {
        browser.scroll_by(scroll);
        // The canvas size is in device pixels: the window size in CSS pixels times the scale.
        let width = (app::WINDOW_WIDTH as f32 * SCREENSHOT_SCALE) as usize;
        let height = (app::WINDOW_HEIGHT as f32 * SCREENSHOT_SCALE) as usize;
        let canvas = browser.render(width, height, SCREENSHOT_SCALE);
        screenshot::save_png(canvas, &path)?;
        eprintln!("saved {width}x{height} screenshot to {path}");
        return Ok(());
    }

    // Window mode: hand control to the winit event loop. `run_app` returns only when the
    // window closes. Until then, winit calls the methods of `app` for each event.
    let mut app = app::App::new(browser);
    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    event_loop.run_app(&mut app).map_err(|e| e.to_string())
}
