//! URL parsing.
//!
//! A browser starts with a URL. This module splits a URL string into its parts:
//! scheme, host, port, and path. The network code uses these parts to open a
//! connection and to send the request.
//!
//! ```text
//! input:  "https://example.com:8443/docs/a.html?q=rust#intro"   (a string)
//! output: Url { scheme: Https, host: "example.com", port: 8443,
//!               path: "/docs/a.html?q=rust", fragment: Some("intro") }
//! ```
//!
//! The parts of a URL. The URL Standard (WHATWG) and RFC 3986 define these names:
//!
//! ```text
//! https://user:pw@example.com:8443/docs/a.html?q=rust#intro
//! \___/   \_____/ \_________/ \__/\__________/ \____/ \___/
//! scheme  userinfo   host     port   path      query  fragment
//!         \______________________/
//!                authority
//! ```
//!
//! Scheme. The scheme is the text before "://". It tells the browser which protocol to
//! use: `http` and `https` load from a server, `file` loads from the local disk.
//! Scheme names are not case-sensitive, so "HTTP" and "http" are the same.
//!
//! Authority. The authority is the part between "//" and the next '/', '?', or '#'.
//! It holds the host, an optional port, and optional user info. The host is a domain
//! name, for example `example.com`, or an IP address. Host names are not case-sensitive.
//!
//! User info. A URL can hold a user name and a password before an '@' sign:
//! `http://user:pw@host/`. Browsers do not show this part, because it can trick a user.
//! This toy removes the user info and does not send it.
//!
//! IPv6 hosts. An IPv6 address contains ':' characters, for example `::1`. The ':' also
//! starts the port. So a URL puts an IPv6 address in square brackets: `http://[::1]:8000/`.
//!
//! Ports. A port is a number from 0 to 65535 that selects one program on the server.
//! Each scheme has a default port: 80 for `http` and 443 for `https`. A URL without a
//! port uses the default port.
//!
//! Path and query. The path names a resource on the server, for example `/docs/a.html`.
//! The query starts with '?' and gives parameters, for example `?q=rust`. The server
//! gets both parts in the request line, so this toy keeps them together in `Url::path`.
//!
//! Fragment. The fragment starts with '#'. It names a part of the page, for example a
//! heading. The browser does not send it to the server. It uses it to scroll the page.
//!
//! Percent-encoding. Some bytes cannot be in a URL, for example a space or a byte that
//! is not ASCII. Percent-encoding writes such a byte as '%' and two hex digits: a space
//! becomes `%20`. A character that is not ASCII becomes its UTF-8 bytes, each encoded.
//!
//! Dot segments. A path segment "." means "this directory", and ".." means "the parent
//! directory". The URL spec removes them, so `/a/b/../c` becomes `/a/c`. Then two forms
//! of the same path give the same `Url`.
//!
//! Relative references. A page can also refer to other URLs with a relative form, for
//! example `/about` or `img/logo.png`. `Url::join` makes a full URL from such a
//! reference and the URL of the current page (the "base URL"). RFC 3986 section 5
//! gives the rules. Real browsers use the full URL Standard parser. It also handles
//! more schemes, internationalized domain names (punycode), and many error cases.
//!
//! File URLs. A `file://` URL names a file on the local disk: `file:///tmp/a.html`.
//! The host is empty (or `localhost`), so the path starts after the third '/'.

/// The protocols that the browser can load.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scheme {
    /// HTTP over a plain TCP connection. Anybody on the network can read the bytes.
    Http,
    /// HTTP inside a TLS connection. TLS encrypts the bytes and checks the server identity.
    Https,
    /// A file on the local disk. There is no server and no network.
    File,
}

impl Scheme {
    /// Returns the scheme name in lowercase, as it appears in a URL before "://".
    fn name(self) -> &'static str {
        match self {
            Scheme::Http => "http",
            Scheme::Https => "https",
            Scheme::File => "file",
        }
    }

    /// Returns the TCP port that the scheme uses when the URL has no port.
    /// `File` returns 0, because a file has no port.
    fn default_port(self) -> u16 {
        match self {
            Scheme::Http => 80,
            Scheme::Https => 443,
            Scheme::File => 0,
        }
    }
}

/// A parsed URL, for example `https://example.com:8443/index.html#intro`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Url {
    /// The protocol, from the text before "://".
    pub scheme: Scheme,
    /// Host name. Empty for `file://` URLs. An IPv6 address keeps its brackets: `[::1]`.
    pub host: String,
    /// TCP port. Zero for `file://` URLs.
    pub port: u16,
    /// Path on the server, or the file path on disk. Always starts with `/`.
    /// For HTTP URLs it also holds the query, for example `/search?q=rust`.
    /// It is percent-encoded (a space is `%20`) and has no "." or ".." segments.
    pub path: String,
    /// The part after '#', without the '#'. It names a part of the page, so the browser
    /// does not send it to the server.
    pub fragment: Option<String>,
}

impl Url {
    /// Parses a full URL string. Returns an error message if the URL is not valid.
    ///
    /// ```text
    /// "http://Example.com"            -> http, host "example.com", port 80, path "/"
    /// "http://localhost:8000/a?q=1"   -> http, host "localhost", port 8000, path "/a?q=1"
    /// "http://[::1]:8000/"            -> http, host "[::1]", port 8000, path "/"
    /// "file:///tmp/a.html"            -> file, host "", port 0, path "/tmp/a.html"
    /// ```
    ///
    /// Errors: no "://", a scheme other than http, https, or file, a port that is not a
    /// number from 0 to 65535, an IPv6 host without ']', or an empty host.
    pub fn parse(input: &str) -> Result<Url, String> {
        // A user can type spaces around the URL in the address bar. They are not part of it.
        let input = input.trim();
        // The scheme is the text before the first "://".
        let (scheme, rest) = input
            .split_once("://")
            .ok_or_else(|| format!("missing '://' in URL: {input}"))?;

        // Scheme names are not case-sensitive (URL spec), so compare them in lowercase.
        let scheme = match scheme.to_ascii_lowercase().as_str() {
            "http" => Scheme::Http,
            "https" => Scheme::Https,
            "file" => Scheme::File,
            other => return Err(format!("scheme not supported: {other}")),
        };

        // Remove the fragment first. A '#' ends the URL, so a '?' or '/' after it is
        // part of the fragment.
        let (rest, fragment) = split_fragment(rest);

        if scheme == Scheme::File {
            // "file:///tmp/a.html" or "file://localhost/tmp/a.html". A file has no query.
            let rest = rest.split_once('?').map_or(rest, |(path, _)| path);
            // The path starts at the first '/'. A host before it ("localhost") is ignored.
            return Ok(Url {
                scheme,
                host: String::new(),
                port: 0,
                path: normalize(rest.find('/').map_or("/", |i| &rest[i..])),
                fragment,
            });
        }

        // The path starts at the first '/'. If there is no '/', the path is "/".
        // A '?' also ends the authority: "http://a.com?q=1" has the path "/?q=1".
        let (authority, path) = match rest.find(['/', '?']) {
            Some(i) if rest[i..].starts_with('?') => (&rest[..i], format!("/{}", &rest[i..])),
            Some(i) => (&rest[..i], rest[i..].to_string()),
            None => (rest, "/".to_string()),
        };

        // The authority is "user:password@host:port". We do not use the user part.
        // Use the last '@', because a password can contain an '@'.
        let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
        // An IPv6 host is in brackets, because it contains ':': "[::1]:8000".
        // For "[::1]:8000", `inner` is "::1]:8000". The ']' is at index 3 of `inner`, so
        // index 4 of `authority`. Plus 1 keeps the ']' in the host: "[::1]" and ":8000".
        // For other hosts, the first ':' starts the port.
        let (host, port) = match authority.strip_prefix('[') {
            Some(inner) => authority.split_at(inner.find(']').ok_or("IPv6 host has no ']'")? + 2),
            None => authority.split_at(authority.find(':').unwrap_or(authority.len())),
        };
        // The port is after ':'. No port, or an empty port, means the default port.
        // `u16` holds 0 to 65535, the range of TCP port numbers, so `parse` rejects
        // a larger number.
        let port = match port.strip_prefix(':').unwrap_or(port) {
            "" => scheme.default_port(),
            p => p
                .parse::<u16>()
                .map_err(|_| format!("port is not valid: {p}"))?,
        };

        // "http:///path" has no host. HTTP cannot connect without a host.
        if host.is_empty() {
            return Err("URL has no host".to_string());
        }

        // Host names are not case-sensitive (DNS), so keep them in lowercase.
        // Then "Example.com" and "example.com" give equal `Url` values.
        Ok(Url {
            scheme,
            host: host.to_ascii_lowercase(),
            port,
            path: normalize(&path),
            fragment,
        })
    }

    /// Makes a full URL from `reference`, relative to this URL.
    ///
    /// | reference           | result (base `https://a.com/x/y.html`) |
    /// |---------------------|----------------------------------------|
    /// | `http://b.com/`     | `http://b.com/`                        |
    /// | `//b.com/z`         | `https://b.com/z`                      |
    /// | `/z`                | `https://a.com/z`                      |
    /// | `z.html`            | `https://a.com/x/z.html`               |
    /// | `../z.html`         | `https://a.com/z.html`                 |
    /// | `?q=1`              | `https://a.com/x/y.html?q=1`           |
    /// | `#top`              | `https://a.com/x/y.html#top`           |
    ///
    /// A reference with a scheme that the browser cannot load, for example `mailto:a@b.c`
    /// or `javascript:void(0)`, is an error.
    ///
    /// The links (`<a href>`), stylesheets (`<link href>`), images (`<img src>`), and
    /// redirects (`Location`) of a page all use this function.
    pub fn join(&self, reference: &str) -> Result<Url, String> {
        // HTML attribute values can have spaces around the URL. The URL spec removes them.
        let reference = reference.trim();
        // A reference with a scheme is absolute. The scheme is before the first ':', and it
        // cannot contain '/' or '?', so "/login?next=https://a.com/" is relative.
        if let Some((scheme, _)) = reference.split_once(':')
            && is_scheme(scheme)
        {
            return match scheme.to_ascii_lowercase().as_str() {
                "http" | "https" | "file" => Url::parse(reference),
                _ => Err(format!("scheme not supported: {scheme}")),
            };
        }
        // A "scheme-relative" reference, "//host/path", keeps only the scheme of the base.
        // Pages use it to load a file with the same protocol as the page.
        if let Some(rest) = reference.strip_prefix("//") {
            return Url::parse(&format!("{}://{rest}", self.scheme.name()));
        }

        // The fragment of the reference replaces the fragment of the base. A reference
        // without a fragment gives a URL without a fragment.
        let (reference, fragment) = split_fragment(reference);
        // The base path without its query: "/x/y.html?q=1" gives "/x/y.html".
        let base = self
            .path
            .split_once('?')
            .map_or(self.path.as_str(), |(p, _)| p);
        // Select the new path from the form of the reference (RFC 3986 section 5.2.2).
        let path = if reference.is_empty() {
            self.path.clone() // Only a fragment, or nothing: the same page.
        } else if reference.starts_with('/') {
            // An absolute path replaces the full base path.
            reference.to_string()
        } else if reference.starts_with('?') {
            format!("{base}{reference}") // A new query for the same path.
        } else {
            // Relative to the directory of the base path: "/x/y.html" gives "/x/".
            // The directory is the base path up to and with its last '/'.
            format!("{}{reference}", &base[..=base.rfind('/').unwrap_or(0)])
        };

        // The scheme, host, and port stay the same as in the base URL.
        // `normalize` removes the ".." segments that the step above can add.
        Ok(Url {
            path: normalize(&path),
            fragment,
            ..self.clone()
        })
    }

    /// The host, and the port if it is not the default port of the scheme:
    /// `example.com` or `localhost:8000`. HTTP sends this in the `Host` header.
    pub fn authority(&self) -> String {
        // The URL spec omits a default port when it writes a URL, so "http://a.com:80/"
        // becomes "http://a.com/".
        if self.port == self.scheme.default_port() {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// Returns true if `other` is the same page, maybe with another fragment.
    ///
    /// A click on `#section` must scroll the current page, not load it again. The
    /// browser uses this check to see the difference.
    pub fn same_document(&self, other: &Url) -> bool {
        // Compare copies that have no fragment.
        Url {
            fragment: None,
            ..self.clone()
        } == Url {
            fragment: None,
            ..other.clone()
        }
    }
}

/// Splits "a.html#top" into "a.html" and `Some("top")`.
///
/// The first '#' starts the fragment. A later '#' is part of the fragment text.
/// "a.html#" gives `Some("")`: an empty fragment is not the same as no fragment.
fn split_fragment(s: &str) -> (&str, Option<String>) {
    match s.split_once('#') {
        Some((rest, fragment)) => (rest, Some(fragment.to_string())),
        None => (s, None),
    }
}

/// Makes the form of a path that `Url` keeps: percent-encoded, with no "." or ".." segments.
///
/// Encoding comes first. Then a path segment that is "%2E" is not a dot segment here.
/// (The URL spec treats "%2E" as "." too. This toy does not.)
fn normalize(path: &str) -> String {
    remove_dot_segments(&encode(path))
}

/// Percent-encodes the characters that cannot be in an HTTP request line: spaces, control
/// characters, `"`, `<`, `>`, `` ` ``, and all characters that are not ASCII.
/// Each byte becomes `%` and two hex digits, so "a b" gives "a%20b". A `%` stays, because the
/// text can already be encoded.
///
/// A character that is not ASCII has more than one byte in UTF-8, so it gives more than one
/// `%XX` group: "é" (bytes C3 A9) gives "%C3%A9".
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    // Work on bytes, not characters. Percent-encoding encodes each UTF-8 byte.
    for byte in s.bytes() {
        // `<= b' '` is the space and the control characters 0x00 to 0x1F.
        // `>= 0x7F` is DEL and all bytes of multi-byte UTF-8 characters.
        if byte <= b' ' || byte >= 0x7F || matches!(byte, b'"' | b'<' | b'>' | b'`') {
            // `{byte:02X}` writes two uppercase hex digits, with a leading zero if necessary.
            out.push_str(&format!("%{byte:02X}"));
        } else {
            out.push(byte as char);
        }
    }
    out
}

/// Replaces each `%` and two hex digits with that byte: "a%20b" gives "a b".
/// The file loader uses this to get the path on disk.
///
/// A `%` without two hex digits after it stays as it is: "100%" gives "100%".
/// Bytes that do not make valid UTF-8 become U+FFFD.
pub fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        // A '%' followed by two hex digits is one encoded byte. `get` returns `None`
        // when fewer than two bytes are left, so a '%' at the end does not panic.
        if bytes[i] == b'%'
            && let Some(byte) = bytes
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    // The decoded bytes are UTF-8 text, for example "%C3%A9" gives the two bytes of "é".
    String::from_utf8_lossy(&out).into_owned()
}

/// Returns true if `s` has the form of a URL scheme: a letter, then letters, digits, '+', '-', or '.'.
///
/// `join` uses this to tell "mailto:a@b.c" (a scheme) from "./a:b" (a relative path).
pub fn is_scheme(s: &str) -> bool {
    let mut chars = s.chars();
    // The first character must be a letter. An empty string is not a scheme.
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Removes "." and ".." segments, for example "/a/b/../c/./d" gives "/a/c/d".
///
/// This follows the idea of RFC 3986 section 5.2.4. A ".." at the root stays at the root:
/// "/../a" gives "/a". The query is not a path, so dots in it stay.
fn remove_dot_segments(path: &str) -> String {
    // Keep the query apart, so a "/../" in "?next=/../" does not change.
    let (path, query) = match path.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (path, None),
    };
    // Use the output segments as a stack: ".." removes the last one.
    let mut out: Vec<&str> = Vec::new();
    // `skip(1)` drops the empty text before the leading '/'.
    for segment in path.split('/').skip(1) {
        match segment {
            "." => {}
            ".." => {
                // `pop` on an empty stack does nothing, so ".." cannot go above the root.
                out.pop();
            }
            s => out.push(s),
        }
    }
    // A path that ends with "/." or "/.." refers to a directory, so keep the last '/'.
    if path.ends_with("/.") || path.ends_with("/..") {
        out.push("");
    }
    // Join the segments again. An empty segment at the end gives a trailing '/'.
    let mut result = format!("/{}", out.join("/"));
    if let Some(q) = query {
        result.push('?');
        result.push_str(q);
    }
    result
}

/// Writes the URL in its text form, for example `http://localhost:8000/a?q=1#top`.
/// The address bar and the log lines show this form.
impl std::fmt::Display for Url {
    /// Writes scheme, "://", authority, path (with query), and "#fragment" if there is one.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}://{}{}",
            self.scheme.name(),
            self.authority(),
            self.path
        )?;
        if let Some(fragment) = &self.fragment {
            write!(f, "#{fragment}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The scheme and host are not case-sensitive, and a URL without a port or path gets
    // the default port 80 and the path "/".
    #[test]
    fn http_with_default_port_and_no_path() {
        let url = Url::parse("http://Example.com").unwrap();
        assert_eq!(url.scheme, Scheme::Http);
        assert_eq!(url.host, "example.com");
        assert_eq!(url.port, 80);
        assert_eq!(url.path, "/");
    }

    // An https URL without a port uses port 443, the default port for TLS.
    #[test]
    fn https_default_port() {
        let url = Url::parse("https://example.com/a").unwrap();
        assert_eq!(url.scheme, Scheme::Https);
        assert_eq!(url.port, 443);
    }

    // All parts of a full URL go to the correct field. The query stays in the path.
    #[test]
    fn http_with_port_path_query_and_fragment() {
        let url = Url::parse("http://localhost:8000/a/b.html?q=1#top").unwrap();
        assert_eq!(url.host, "localhost");
        assert_eq!(url.port, 8000);
        assert_eq!(url.path, "/a/b.html?q=1");
        assert_eq!(url.fragment.as_deref(), Some("top"));
    }

    // A '?' directly after the host ends the authority, and the path becomes "/".
    #[test]
    fn query_without_path() {
        let url = Url::parse("http://a.com?q=1").unwrap();
        assert_eq!(url.host, "a.com");
        assert_eq!(url.path, "/?q=1");
    }

    // A file URL has an empty host, and its path starts after the third '/'.
    #[test]
    fn file_url() {
        let url = Url::parse("file:///tmp/test.html").unwrap();
        assert_eq!(url.scheme, Scheme::File);
        assert_eq!(url.path, "/tmp/test.html");
    }

    // A file path drops the fragment, the query, and a "localhost" host. Dot segments go too.
    #[test]
    fn file_url_without_fragment_query_or_host() {
        assert_eq!(
            Url::parse("file:///tmp/a.html#sec").unwrap().path,
            "/tmp/a.html"
        );
        assert_eq!(Url::parse("http://a.com/x/../y").unwrap().path, "/y");
        assert_eq!(
            Url::parse("file:///tmp/a.html?x=1").unwrap().path,
            "/tmp/a.html"
        );
        assert_eq!(Url::parse("file://localhost/tmp/a").unwrap().path, "/tmp/a");
    }

    // An empty port, an IPv6 host in brackets, and user info all parse correctly.
    #[test]
    fn authority_forms() {
        let url = Url::parse("http://host:/x").unwrap();
        assert_eq!((url.host.as_str(), url.port), ("host", 80));
        let url = Url::parse("http://[::1]:8000/").unwrap();
        assert_eq!((url.host.as_str(), url.port), ("[::1]", 8000));
        assert_eq!(url.to_string(), "http://[::1]:8000/");
        let url = Url::parse("http://user:pw@h.com/").unwrap();
        assert_eq!(url.host, "h.com");
    }

    // Spaces and non-ASCII characters get percent-encoded. Text that is already encoded
    // does not get encoded two times.
    #[test]
    fn paths_are_encoded() {
        let base = Url::parse("https://a.com/x/").unwrap();
        assert_eq!(base.join("my file.html").unwrap().path, "/x/my%20file.html");
        assert_eq!(base.join("caf\u{e9}").unwrap().path, "/x/caf%C3%A9");
        assert_eq!(base.join("a%20b").unwrap().path, "/x/a%20b");
        assert_eq!(decode("/x/my%20file.html"), "/x/my file.html");
    }

    // A missing scheme, an unknown scheme, a bad port, and a missing host are errors.
    #[test]
    fn errors() {
        assert!(Url::parse("example.com").is_err());
        assert!(Url::parse("ftp://example.com").is_err());
        assert!(Url::parse("http://example.com:abc/").is_err());
        assert!(Url::parse("http:///path").is_err());
    }

    // Parse then display gives the same text. The port shows only when it is not the default.
    #[test]
    fn display_round_trip() {
        for s in [
            "http://example.com/",
            "https://example.com/",
            "http://localhost:8000/x",
            "https://localhost:80/x",
            "file:///tmp/a.html",
        ] {
            assert_eq!(Url::parse(s).unwrap().to_string(), s);
        }
    }

    // Each form of relative reference resolves against the base URL as RFC 3986 says.
    #[test]
    fn join_references() {
        let base = Url::parse("https://a.com/x/y.html?q=1").unwrap();
        let cases = [
            ("http://b.com/", "http://b.com/"),
            ("//b.com/z", "https://b.com/z"),
            ("/z", "https://a.com/z"),
            ("z.html", "https://a.com/x/z.html"),
            ("../z.html", "https://a.com/z.html"),
            ("./z/../w?k=v", "https://a.com/x/w?k=v"),
            ("..", "https://a.com/"),
            ("../../../z", "https://a.com/z"),
            ("?page=2", "https://a.com/x/y.html?page=2"),
            (
                "/login?next=https://a.com/",
                "https://a.com/login?next=https://a.com/",
            ),
        ];
        for (reference, expected) in cases {
            assert_eq!(
                base.join(reference).unwrap().to_string(),
                expected,
                "{reference}"
            );
        }
    }

    // A fragment-only reference stays on the same document. Schemes that the browser
    // cannot load are errors, and a ':' in a relative path is not a scheme.
    #[test]
    fn join_fragments_and_other_schemes() {
        let base = Url::parse("https://a.com/x/y.html").unwrap();
        let top = base.join("#top").unwrap();
        assert!(top.same_document(&base));
        assert_eq!(top.fragment.as_deref(), Some("top"));
        assert_eq!(base.join("").unwrap(), base);
        assert_eq!(
            base.join("z.html#part").unwrap().to_string(),
            "https://a.com/x/z.html#part"
        );
        assert!(base.join("mailto:someone@example.com").is_err());
        assert!(base.join("javascript:void(0)").is_err());
        // A colon later in a relative path is not a scheme.
        assert_eq!(
            base.join("./a:b").unwrap().to_string(),
            "https://a.com/x/a:b"
        );
    }

    // A relative reference keeps the port of the base URL.
    #[test]
    fn join_keeps_port() {
        let base = Url::parse("http://localhost:8000/a/").unwrap();
        assert_eq!(
            base.join("b").unwrap().to_string(),
            "http://localhost:8000/a/b"
        );
    }
}
