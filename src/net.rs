//! Network loading.
//!
//! This module gets the bytes of a page. For `http://` URLs it opens a TCP
//! connection, sends an HTTP/1.1 request as plain text, and reads the response.
//! For `file://` URLs it reads the file from disk.
//!
//! ```text
//! Url ──> fetch ──> connect (TCP) ──> send request ──> read response ──> Response
//!                                                         (status, headers, body)
//! ```
//!
//! TCP. The Transmission Control Protocol gives a reliable stream of bytes between two
//! programs. The browser connects to an IP address and a port. DNS changes the host name
//! into IP addresses first. TCP delivers the bytes in order and sends lost bytes again.
//!
//! HTTP/1.1. HTTP is a text protocol on top of TCP. The browser sends one request, and
//! the server sends one response. A request is a request line, headers, and an empty line:
//!
//! ```text
//! GET /index.html HTTP/1.1     <- method, path (with query), version
//! Host: example.com            <- headers, one "Name: value" on each line
//! Connection: close
//!                              <- empty line: end of the headers
//! ```
//!
//! An HTTP response has three parts:
//!
//! ```text
//! HTTP/1.1 200 OK            <- status line
//! Content-Type: text/html    <- headers, one on each line
//!                            <- empty line
//! <html>...</html>           <- body
//! ```
//!
//! Each line ends with "\r\n" (carriage return, line feed). The status code tells the
//! result: 2xx is success, 3xx is a redirect, 4xx is a client error (404: not found),
//! and 5xx is a server error. Real browsers keep connections open for more requests,
//! and also use HTTP/2 and HTTP/3. They also send cookies, cache responses, and decode
//! compressed bodies (gzip, br). This toy does none of that.
//!
//! Timeouts. A server can stop and send nothing. Without a limit, the browser waits for
//! a very long time. So each read has a timeout.
//!
//! File URLs. A `file://` URL has no server. The browser reads the file from the local
//! disk, and the result looks like an HTTP response with status 200.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use crate::url::{Scheme, Url};

/// A loaded page.
#[derive(Debug)]
pub struct Response {
    /// Status code, for example 200 or 404. Files always get 200.
    pub status: u16,
    /// Reason text after the status code, for example "OK".
    pub reason: String,
    /// Header names are in lowercase, because HTTP header names are not case-sensitive.
    pub headers: HashMap<String, String>,
    /// The body as text. This version reads all bodies as UTF-8 text.
    pub body: String,
}

/// Loads the resource at `url`. Selects the loader from the scheme.
///
/// Returns the response, also for an error status such as 404: the page shows
/// the body that the server sent. Returns `Err` when the connection or the response
/// fails.
pub fn fetch(url: &Url) -> Result<Response, String> {
    match url.scheme {
        Scheme::Http => fetch_http(url),
        Scheme::File => fetch_file(url),
    }
}

/// Reads a `file://` URL from the local disk. Returns a response with status 200 and
/// no headers, so the rest of the browser treats it like an HTTP page.
/// Returns `Err` if the file does not exist or cannot be read.
fn fetch_file(url: &Url) -> Result<Response, String> {
    let body =
        std::fs::read_to_string(&url.path).map_err(|e| format!("cannot read {}: {e}", url.path))?;
    Ok(Response {
        status: 200,
        reason: "OK".to_string(),
        headers: HashMap::new(),
        body,
    })
}

/// Loads an `http://` URL: connects, sends the request, and parses the response.
/// Returns `Err` if a network step fails or the response is not valid HTTP.
fn fetch_http(url: &Url) -> Result<Response, String> {
    // TCP connects to "host:port". `TcpStream::connect` asks DNS for the IP addresses of
    // the host first.
    let address = format!("{}:{}", url.host, url.port);
    let mut stream =
        TcpStream::connect(&address).map_err(|e| format!("cannot connect to {address}: {e}"))?;
    // A read that waits longer than 10 seconds fails with an error. Then a server that
    // stops in the middle of a response cannot block the browser.
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;

    // "Connection: close" tells the server to close the socket after the
    // response. Then "read to end" gives us the full response.
    // HTTP/1.1 requires the `Host` header: one IP address can serve many sites, and the
    // server uses `Host` to select the site. `User-Agent` names the browser.
    let request = format!(
        "GET {path} HTTP/1.1\r\n\
         Host: {host}\r\n\
         Connection: close\r\n\
         User-Agent: toy-browser/0.1\r\n\
         \r\n",
        path = url.path,
        host = url.host,
    );
    // `write_all` repeats the write until TCP accepts all bytes.
    stream
        .write_all(request.as_bytes())
        .map_err(|e| format!("cannot send request: {e}"))?;

    // Read until the server closes the connection.
    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("cannot read response: {e}"))?;

    // This version treats the full response as text. Bytes that are not valid UTF-8
    // become U+FFFD, the replacement character.
    parse_response(&String::from_utf8_lossy(&raw))
}

/// Splits the raw response text into status, headers, and body.
///
/// Returns `Err` if there is no empty line after the headers, or if the status line
/// has no number.
fn parse_response(raw: &str) -> Result<Response, String> {
    // The first "\r\n\r\n" is the end of the last header line plus the empty line.
    // The text before it is the head, and the text after it is the body.
    let (head, body) = raw
        .split_once("\r\n\r\n")
        .ok_or("response has no empty line after the headers")?;
    let mut lines = head.split("\r\n");

    // Status line: "HTTP/1.1 200 OK". The reason text can contain spaces.
    // `splitn(3, ' ')` gives at most 3 parts, so "Not Found" stays one part.
    let status_line = lines.next().ok_or("response is empty")?;
    let mut parts = status_line.splitn(3, ' ');
    let _version = parts.next();
    let status = parts
        .next()
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("status line is not valid: {status_line}"))?;
    let reason = parts.next().unwrap_or("").to_string();

    // Each header line is "Name: value". The value starts after the first ':', so a
    // value can contain ':', for example "Location: http://a.com/". Spaces around the
    // value are not part of it. A repeated header keeps only its last value.
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }

    Ok(Response {
        status,
        reason,
        headers,
        body: body.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // The status line, header names (lowercase), trimmed header values, and the body
    // parse correctly. A "\r\n\r\n" inside the body does not end the body.
    #[test]
    fn parses_status_headers_and_body() {
        let raw = "HTTP/1.1 404 Not Found\r\n\
                   Content-Type: text/html\r\n\
                   X-Test:  value with spaces \r\n\
                   \r\n\
                   <h1>Missing</h1>\r\n\r\nmore";
        let r = parse_response(raw).unwrap();
        assert_eq!(r.status, 404);
        assert_eq!(r.reason, "Not Found");
        assert_eq!(r.headers["content-type"], "text/html");
        assert_eq!(r.headers["x-test"], "value with spaces");
        assert_eq!(r.body, "<h1>Missing</h1>\r\n\r\nmore");
    }

    // An empty response, a response with no empty line, and a bad status line are errors.
    #[test]
    fn rejects_bad_responses() {
        assert!(parse_response("").is_err());
        assert!(parse_response("HTTP/1.1 200 OK\r\n").is_err());
        assert!(parse_response("garbage\r\n\r\n").is_err());
    }
}
