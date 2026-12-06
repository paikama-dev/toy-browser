//! A toy web browser, made to learn how browsers work.
//!
//! Pipeline (stages are added one at a time):
//! URL -> fetch -> HTML parse -> DOM -> CSS parse -> style -> layout -> paint -> pixels
//!
//! ```text
//! "http://example.com"                          a string that the user types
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
//! Done: fetch (http, file).
//!
//! A real browser has the same stages. It also runs JavaScript, which can change the DOM
//! at any time, so it runs style, layout, and paint again after each change. It uses
//! many processes for security and the GPU for drawing. This toy has no JavaScript.
//!
//! Usage: `browser [URL]`
//! - The browser loads the URL and prints the response to stdout: the request line, the
//!   status line, the headers (sorted by name), an empty line, and the body.
//! - It does not open a window.

mod net;
mod url;

/// The page that the browser loads when the command line gives no URL.
const DEFAULT_URL: &str = "http://example.com";

/// Runs the browser. On an error, prints the message to stderr and exits with status 1.
/// A status that is not 0 tells a shell script that the command failed.
fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

/// Reads the URL from the command line, loads it, and prints the response to stdout.
/// Returns `Err` for a bad URL or a failed load.
fn run() -> Result<(), String> {
    // `nth(1)` is the first argument after the program name. Without it, load `DEFAULT_URL`.
    let input = std::env::args().nth(1).unwrap_or(DEFAULT_URL.to_string());
    // Split the text into scheme, host, port, and path. A bad URL stops here with an error.
    let url = url::Url::parse(&input)?;

    // Show the method and the URL before the load starts. Then a slow server does not look
    // like a program that stopped.
    println!("GET {url}");
    // Connect to the server, send the request, and read the full response.
    let response = net::fetch(&url)?;
    // The status code and the reason text, for example "200 OK".
    println!("{} {}", response.status, response.reason);
    // A `HashMap` has no fixed order. Sort the header names, so each run prints the
    // headers in the same order.
    let mut names: Vec<_> = response.headers.keys().collect();
    names.sort();
    for name in names {
        println!("{name}: {}", response.headers[name]);
    }
    // An empty line between the headers and the body, as in the HTTP response.
    println!();
    print!("{}", response.body);
    Ok(())
}
