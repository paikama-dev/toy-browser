//! Network loading.
//!
//! This module gets the bytes of a page. For `http://` URLs it opens a TCP
//! connection, sends an HTTP/1.1 request as plain text, and reads the response.
//! For `https://` URLs it does the same, but first it starts TLS on the TCP
//! connection. TLS encrypts the bytes and checks the server certificate.
//! The HTTP text in the encrypted connection is the same.
//! For `file://` URLs it reads the file from disk.
//!
//! ```text
//! Url ──> fetch ──> connect (TCP) ──> [TLS] ──> send request ──> read response ──> Response
//!                                                                 (status, headers, bytes)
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
//! Chunked bodies. With `Transfer-Encoding: chunked`, the server sends the body in
//! parts. Each part starts with its length in hexadecimal. A part of length 0 ends the
//! body. The server uses this when it does not know the full length before it starts.
//!
//! HTTPS. `https://` puts TLS (Transport Layer Security) between TCP and HTTP. In the
//! TLS handshake, the server sends a certificate. A certificate authority (CA) signs the
//! certificate, and the operating system keeps a list of trusted CA certificates. The
//! browser checks the signature and checks that the certificate names the host. Then
//! both sides agree on keys, and TLS encrypts all later bytes.
//!
//! Redirects. A status of 301, 302, 303, 307, or 308 tells the browser to load the URL
//! in the `Location` header. The browser follows a chain of redirects, up to a limit.
//!
//! Timeouts. A server can stop and send nothing. Without a limit, the browser waits for
//! a very long time. So each connect, read, and write has a timeout.
//!
//! Parallel fetches. A page can need many stylesheets and images. Most of the time of
//! a request is a wait for the network, so the browser sends many requests at the same
//! time. A limit on the number of threads stops a large page from using too many.
//!
//! File URLs. A `file://` URL has no server. The browser reads the file from the local
//! disk, and the result looks like an HTTP response with status 200.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crate::url::{Scheme, Url};

/// The browser stops after this number of redirects, so a redirect loop cannot run forever.
const MAX_REDIRECTS: usize = 10;

/// The most requests that `parallel_map` sends at the same time. Browsers use a limit of
/// about 6 connections for each server.
const MAX_PARALLEL: usize = 8;

/// How long to wait for a connection, and for each read and write.
const TIMEOUT: Duration = Duration::from_secs(10);

/// A loaded page.
#[derive(Debug)]
pub struct Response {
    /// The URL of the page after all redirects.
    pub url: Url,
    /// Status code, for example 200 or 404. Files always get 200.
    pub status: u16,
    /// Reason text after the status code, for example "OK".
    pub reason: String,
    /// Header names are in lowercase, because HTTP header names are not case-sensitive.
    pub headers: HashMap<String, String>,
    /// The body. Use `text` for a text file.
    pub bytes: Vec<u8>,
}

impl Response {
    /// The body as text. Bytes that are not valid UTF-8 become U+FFFD.
    ///
    /// This toy treats all text as UTF-8. Real browsers read the `charset` from the
    /// `Content-Type` header or a `<meta>` tag, and can decode other encodings.
    pub fn text(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.bytes)
    }
}

/// Loads the resource at `url`. Follows redirects.
///
/// Returns the final response, also for an error status such as 404: the page shows
/// the body that the server sent. Returns `Err` when the connection or the response
/// fails, when a redirect has no `Location`, or after `MAX_REDIRECTS` redirects.
pub fn fetch(url: &Url) -> Result<Response, String> {
    let mut url = url.clone();
    // One first request plus up to `MAX_REDIRECTS` redirects.
    for _ in 0..=MAX_REDIRECTS {
        let response = fetch_once(&url)?;
        // 301 and 308 are permanent moves. 302, 303, and 307 are temporary. All of them
        // name the new URL in `Location`. A GET request stays a GET for all five.
        if !matches!(response.status, 301 | 302 | 303 | 307 | 308) {
            return Ok(response);
        }
        let location = response
            .headers
            .get("location")
            .ok_or_else(|| format!("redirect {} has no Location header", response.status))?;
        // The Location value can be relative, for example "/new-page".
        let mut next = url.join(location)?;
        // A Location without a fragment keeps the fragment of the request.
        if next.fragment.is_none() {
            next.fragment = url.fragment.clone();
        }
        eprintln!("{} {} -> {next}", response.status, response.reason);
        url = next;
    }
    Err(format!("more than {MAX_REDIRECTS} redirects"))
}

/// Calls `f` for each item, on at most `MAX_PARALLEL` threads. Returns the results in the
/// order of `items`. If `f` panics, the result for that item is an error.
///
/// A page can need many other files: stylesheets and images. Each request spends most of
/// its time waiting for the network, so browsers send them in parallel. But a page with
/// 2000 images must not start 2000 threads and connections. Each worker thread takes the
/// next item until no items are left.
///
/// ```text
/// items:    [a, b, c, d, e]
/// worker 1: a, d            (each worker takes the next free index)
/// worker 2: b, c, e
/// result:   [f(a), f(b), f(c), f(d), f(e)]   (sorted back into item order)
/// ```
pub fn parallel_map<T, R, F>(items: &[T], f: F) -> Vec<Result<R, String>>
where
    T: Sync,
    R: Send,
    F: Fn(&T) -> Result<R, String> + Sync,
{
    // The index of the next item that no worker took yet. All workers share it.
    let next = AtomicUsize::new(0);
    // `thread::scope` waits for all its threads before it returns. So the threads can
    // borrow `items`, `f`, and `next` from this stack frame.
    let mut results: Vec<(usize, Result<R, String>)> = std::thread::scope(|scope| {
        // Start no more workers than items: 3 images need only 3 threads.
        let workers: Vec<_> = (0..MAX_PARALLEL.min(items.len()))
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        // `fetch_add` returns the old value and adds 1 in one atomic step.
                        // So two workers never get the same index. `Relaxed` is enough,
                        // because only the counter itself must be atomic.
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(i) else {
                            break done;
                        };
                        // A bug in a decoder must not stop the browser.
                        let result =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(item)))
                                .unwrap_or_else(|_| Err("worker thread panicked".to_string()));
                        // Keep the index with the result, to restore the order later.
                        done.push((i, result));
                    }
                })
            })
            .collect();
        // Wait for each worker and collect the results of all of them.
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("a worker catches panics"))
            .collect()
    });
    // The workers finish in any order. Sort by index to match the order of `items`.
    results.sort_by_key(|(i, _)| *i);
    results.into_iter().map(|(_, r)| r).collect()
}

/// Loads one URL, with no redirects. Selects the loader from the scheme.
fn fetch_once(url: &Url) -> Result<Response, String> {
    match url.scheme {
        Scheme::Http | Scheme::Https => fetch_http(url),
        Scheme::File => fetch_file(url),
    }
}

/// Reads a `file://` URL from the local disk. Returns a response with status 200 and
/// no headers, so the rest of the browser treats it like an HTTP page.
/// Returns `Err` if the file does not exist or cannot be read.
fn fetch_file(url: &Url) -> Result<Response, String> {
    // The URL path is percent-encoded. The path on disk is not: "%20" is a space.
    let path = crate::url::decode(&url.path);
    let bytes = std::fs::read(&path).map_err(|e| format!("cannot read {path}: {e}"))?;
    Ok(Response {
        url: url.clone(),
        status: 200,
        reason: "OK".to_string(),
        headers: HashMap::new(),
        bytes,
    })
}

/// Loads an `http://` or `https://` URL: connects, starts TLS for https, sends the
/// request, and parses the response. Returns `Err` if a network step fails or the
/// response is not valid HTTP.
fn fetch_http(url: &Url) -> Result<Response, String> {
    let tcp = connect(&url.host, url.port)
        .map_err(|e| format!("cannot connect to {}: {e}", url.authority()))?;
    // A read or write that waits longer than `TIMEOUT` fails with an error. Then a
    // server that stops in the middle of a response cannot block the browser.
    tcp.set_read_timeout(Some(TIMEOUT))
        .map_err(|e| e.to_string())?;
    tcp.set_write_timeout(Some(TIMEOUT))
        .map_err(|e| e.to_string())?;

    let raw = if url.scheme == Scheme::Https {
        // The TLS handshake uses the host name to check the server certificate.
        // On macOS, native-tls uses the system Security framework and the system root certificates.
        // One connector is enough for all requests.
        // `OnceLock` makes the connector on the first https request. All later requests
        // and all threads use the same one.
        static CONNECTOR: OnceLock<Result<native_tls::TlsConnector, String>> = OnceLock::new();
        let connector = CONNECTOR
            .get_or_init(|| native_tls::TlsConnector::new().map_err(|e| e.to_string()))
            .as_ref()
            .map_err(Clone::clone)?;
        // `connect` does the handshake on the TCP stream. It fails if the certificate is
        // expired, not signed by a trusted CA, or for a different host name.
        let tls = connector
            .connect(&url.host, tcp)
            .map_err(|e| format!("TLS handshake with {} failed: {e}", url.host))?;
        exchange(tls, url)?
    } else {
        exchange(tcp, url)?
    };

    parse_response(url, &raw)
}

/// Opens a TCP connection to the first address of `host` that answers in `TIMEOUT`.
/// Without a timeout, a host that does not answer blocks the window for more than a minute.
///
/// One host name can have many addresses, for example an IPv6 and an IPv4 address.
/// Returns the error of the last address if no address answers.
fn connect(host: &str, port: u16) -> std::io::Result<TcpStream> {
    // An IPv6 host is in brackets in the URL, for example "[::1]".
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let mut last_error = None;
    // `to_socket_addrs` asks DNS for the addresses of the host name. An IP address
    // gives itself, with no DNS lookup.
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, TIMEOUT) {
            Ok(tcp) => return Ok(tcp),
            Err(e) => last_error = Some(e),
        }
    }
    Err(last_error.unwrap_or_else(|| std::io::Error::other("host has no address")))
}

/// Sends the request on `stream` and reads the full response.
/// `stream` is a plain TCP stream or a TLS stream: the HTTP text is the same for both.
fn exchange<S: Read + Write>(mut stream: S, url: &Url) -> Result<Vec<u8>, String> {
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
        host = url.authority(),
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
    Ok(raw)
}

/// Splits raw response bytes into status, headers, and body.
///
/// We work on bytes, not text. Chunk lengths count bytes, and one character
/// can use more than one byte in UTF-8.
///
/// Returns `Err` if there is no empty line after the headers, or if the status line
/// has no number.
fn parse_response(url: &Url, raw: &[u8]) -> Result<Response, String> {
    // The first "\r\n\r\n" is the end of the last header line plus the empty line.
    // The body starts after these 4 bytes.
    let split = find(raw, b"\r\n\r\n").ok_or("response has no empty line after the headers")?;
    let head = String::from_utf8_lossy(&raw[..split]);
    let body = &raw[split + 4..];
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

    // The header lists codings in the order that the server used them, for example
    // "gzip, chunked". Chunked is always the last one.
    let chunked = headers.get("transfer-encoding").is_some_and(|v| {
        v.rsplit(',')
            .next()
            .is_some_and(|last| last.trim().eq_ignore_ascii_case("chunked"))
    });
    // Without chunked coding, "Connection: close" makes the body all bytes up to the
    // end of the stream. So this toy does not need `Content-Length`.
    let body = if chunked {
        decode_chunked(body)?
    } else {
        body.to_vec()
    };

    Ok(Response {
        url: url.clone(),
        status,
        reason,
        headers,
        bytes: body,
    })
}

/// Joins the parts of a chunked body.
///
/// ```text
/// 5\r\n          <- length of the next part, in hexadecimal
/// Hello\r\n      <- 5 bytes of data
/// 7;ext=1\r\n    <- a length can have extensions after ';'. We ignore them.
/// , world\r\n
/// 0\r\n          <- length 0: no more parts
/// \r\n
/// ```
///
/// Returns `Err` if a length is not hexadecimal or a part is shorter than its length.
/// Header lines after the last part ("trailers") are ignored.
fn decode_chunked(mut data: &[u8]) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    loop {
        // Read the length line up to its "\r\n".
        let line_end = find(data, b"\r\n").ok_or("chunk length line has no end")?;
        let line = String::from_utf8_lossy(&data[..line_end]);
        let hex = line.split(';').next().unwrap_or("").trim();
        let length = usize::from_str_radix(hex, 16)
            .map_err(|_| format!("chunk length is not valid: {hex:?}"))?;
        data = &data[line_end + 2..];
        if length == 0 {
            return Ok(body);
        }
        // A very large length must not overflow.
        // The data must hold `length` bytes plus the "\r\n" after them.
        if length.checked_add(2).is_none_or(|end| data.len() < end) {
            return Err("chunk is shorter than its length".to_string());
        }
        body.extend_from_slice(&data[..length]);
        data = &data[length + 2..]; // Skip the data and its "\r\n".
    }
}

/// Returns the position of the first `needle` in `haystack`.
///
/// `windows` gives each run of `needle.len()` bytes in turn. This is slow for large data,
/// but the HTTP headers are short.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A URL for `parse_response`. The tests do not connect to it.
    fn test_url() -> Url {
        Url::parse("http://test/").unwrap()
    }

    // The status line, header names (lowercase), trimmed header values, and the body
    // parse correctly. A "\r\n\r\n" inside the body does not end the body.
    #[test]
    fn parses_status_headers_and_body() {
        let raw = b"HTTP/1.1 404 Not Found\r\n\
                   Content-Type: text/html\r\n\
                   X-Test:  value with spaces \r\n\
                   \r\n\
                   <h1>Missing</h1>\r\n\r\nmore";
        let r = parse_response(&test_url(), raw).unwrap();
        assert_eq!(r.status, 404);
        assert_eq!(r.reason, "Not Found");
        assert_eq!(r.headers["content-type"], "text/html");
        assert_eq!(r.headers["x-test"], "value with spaces");
        assert_eq!(r.text(), "<h1>Missing</h1>\r\n\r\nmore");
    }

    // An empty response, a response with no empty line, and a bad status line are errors.
    #[test]
    fn rejects_bad_responses() {
        assert!(parse_response(&test_url(), b"").is_err());
        assert!(parse_response(&test_url(), b"HTTP/1.1 200 OK\r\n").is_err());
        assert!(parse_response(&test_url(), b"garbage\r\n\r\n").is_err());
    }

    // A chunked body joins its parts and ignores chunk extensions.
    #[test]
    fn decodes_chunked_body() {
        let raw = b"HTTP/1.1 200 OK\r\n\
                   Transfer-Encoding: chunked\r\n\
                   \r\n\
                   5\r\nHello\r\n\
                   7;ext=1\r\n, world\r\n\
                   0\r\n\r\n";
        assert_eq!(
            parse_response(&test_url(), raw).unwrap().text(),
            "Hello, world"
        );
    }

    // Chunk lengths count bytes, not characters, and are hexadecimal.
    #[test]
    fn chunk_length_counts_bytes() {
        // "é" is 2 bytes in UTF-8, so "café" is 5 bytes. "A" is 0xA = 10 bytes.
        let data = "5\r\ncafé\r\nA\r\n0123456789\r\n0\r\n\r\n".as_bytes();
        assert_eq!(decode_chunked(data).unwrap(), "café0123456789".as_bytes());
    }

    // A bad hex length, a short part, a missing "\r\n", and a length that overflows are
    // errors, not panics.
    #[test]
    fn rejects_bad_chunks() {
        assert!(decode_chunked(b"zz\r\nabc\r\n0\r\n\r\n").is_err());
        assert!(decode_chunked(b"10\r\nshort\r\n").is_err());
        assert!(decode_chunked(b"5\r\nHello").is_err());
        assert!(decode_chunked(b"ffffffffffffffff\r\nabc").is_err());
    }

    // The body is chunked when "chunked" is the last coding in the list.
    #[test]
    fn chunked_is_the_last_coding() {
        let raw = b"HTTP/1.1 200 OK\r\n\
                   Transfer-Encoding: identity, chunked\r\n\
                   \r\n\
                   2\r\nok\r\n0\r\n\r\n";
        assert_eq!(parse_response(&test_url(), raw).unwrap().text(), "ok");
    }

    // The results come back in the order of the items, although the threads finish in
    // any order.
    #[test]
    fn parallel_map_keeps_the_order() {
        let items: Vec<u32> = (0..100).collect();
        let doubled: Vec<u32> = parallel_map(&items, |i| Ok(i * 2))
            .into_iter()
            .map(Result::unwrap)
            .collect();
        assert_eq!(doubled, (0..100).map(|i| i * 2).collect::<Vec<_>>());
    }
}
