//! URL parsing.
//!
//! A browser starts with a URL. This module splits a URL string into its parts:
//! scheme, host, port, and path. The network code uses these parts to open a
//! connection and to send the request.
//!
//! ```text
//! input:  "http://example.com:8080/docs/a.html?q=rust"   (a string)
//! output: Url { scheme: Http, host: "example.com", port: 8080,
//!               path: "/docs/a.html?q=rust" }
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
//! use: `http` loads from a server, `file` loads from the local disk.
//! Scheme names are not case-sensitive, so "HTTP" and "http" are the same.
//!
//! Authority. The authority is the part between "//" and the next '/'.
//! It holds the host and an optional port. The host is a domain
//! name, for example `example.com`, or an IP address. Host names are not case-sensitive.
//!
//! Ports. A port is a number from 0 to 65535 that selects one program on the server.
//! The default port of `http` is 80. A URL without a port uses the default port.
//!
//! Path and query. The path names a resource on the server, for example `/docs/a.html`.
//! The query starts with '?' and gives parameters, for example `?q=rust`. The server
//! gets both parts in the request line, so this toy keeps them together in `Url::path`.
//!
//! Real browsers use the full URL Standard parser. It also handles more schemes,
//! internationalized domain names (punycode), and many error cases.
//!
//! File URLs. A `file://` URL names a file on the local disk: `file:///tmp/a.html`.
//! The host is empty, so the path starts after the third '/'.

/// The protocols that the browser can load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scheme {
    /// HTTP over a plain TCP connection. Anybody on the network can read the bytes.
    Http,
    /// A file on the local disk. There is no server and no network.
    File,
}

/// A parsed URL, for example `https://example.com:8443/index.html#intro`.
#[derive(Debug, Clone, PartialEq, Eq)]
/// A parsed URL, for example `http://example.com:8080/index.html`.
pub struct Url {
    /// The protocol, from the text before "://".
    pub scheme: Scheme,
    /// Host name. Empty for `file://` URLs.
    pub host: String,
    /// TCP port. Zero for `file://` URLs.
    pub port: u16,
    /// Path on the server, or the file path on disk. Always starts with `/`.
    /// For HTTP URLs it also holds the query, for example `/search?q=rust`.
    pub path: String,
}

impl Url {
    /// Parses a URL string. Returns an error message if the URL is not valid.
    ///
    /// ```text
    /// "http://Example.com"            -> http, host "example.com", port 80, path "/"
    /// "http://localhost:8000/a?q=1"   -> http, host "localhost", port 8000, path "/a?q=1"
    /// "file:///tmp/a.html"            -> file, host "", port 0, path "/tmp/a.html"
    /// ```
    ///
    /// Errors: no "://", a scheme other than http or file, a port that is not a number
    /// from 0 to 65535, or an empty host.
    pub fn parse(input: &str) -> Result<Url, String> {
        // Spaces around the URL are not part of it.
        let input = input.trim();
        // The scheme is the text before the first "://".
        let (scheme, rest) = input
            .split_once("://")
            .ok_or_else(|| format!("missing '://' in URL: {input}"))?;

        // Scheme names are not case-sensitive (URL spec), so compare them in lowercase.
        match scheme.to_ascii_lowercase().as_str() {
            "http" => Self::parse_http(rest),
            // The path is all the text after "file://": "file:///tmp/a.html" gives "/tmp/a.html".
            "file" => Ok(Url {
                scheme: Scheme::File,
                host: String::new(),
                port: 0,
                path: rest.to_string(),
            }),
            // Other schemes, for example "ftp", need other protocols.
            other => Err(format!("scheme not supported: {other}")),
        }
    }

    /// Parses the part after `http://`, for example `example.com:8080/a/b`.
    fn parse_http(rest: &str) -> Result<Url, String> {
        // The path starts at the first '/'. If there is no '/', the path is "/".
        let (authority, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };

        // The authority can contain a port after ':'. `u16` holds 0 to 65535, the range of
        // TCP port numbers, so `parse` rejects a larger number.
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => {
                let port = port
                    .parse::<u16>()
                    .map_err(|_| format!("port is not valid: {port}"))?;
                (host, port)
            }
            // No port: use 80, the default port of http.
            None => (authority, 80),
        };

        // "http:///path" has no host. HTTP cannot connect without a host.
        if host.is_empty() {
            return Err("URL has no host".to_string());
        }

        // Host names are not case-sensitive (DNS), so keep them in lowercase.
        // Then "Example.com" and "example.com" give equal `Url` values.
        Ok(Url {
            scheme: Scheme::Http,
            host: host.to_ascii_lowercase(),
            port,
            path: path.to_string(),
        })
    }
}

/// Writes the URL in its text form, for example `http://localhost:8000/a?q=1`.
/// The log lines and the window title show this form.
impl std::fmt::Display for Url {
    /// Writes scheme, "://", host, the port if it is not the default port, and path (with
    /// query).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.scheme {
            // The URL spec omits a default port when it writes a URL, so "http://a.com:80/"
            // becomes "http://a.com/".
            Scheme::Http if self.port == 80 => write!(f, "http://{}{}", self.host, self.path),
            Scheme::Http => write!(f, "http://{}:{}{}", self.host, self.port, self.path),
            // A file URL has no host and no port.
            Scheme::File => write!(f, "file://{}", self.path),
        }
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

    // A port and a path with a query go to the correct fields. The query stays in the path.
    #[test]
    fn http_with_port_and_path() {
        let url = Url::parse("http://localhost:8000/a/b.html?q=1").unwrap();
        assert_eq!(url.host, "localhost");
        assert_eq!(url.port, 8000);
        assert_eq!(url.path, "/a/b.html?q=1");
    }

    // A file URL has an empty host, and its path starts after the third '/'.
    #[test]
    fn file_url() {
        let url = Url::parse("file:///tmp/test.html").unwrap();
        assert_eq!(url.scheme, Scheme::File);
        assert_eq!(url.path, "/tmp/test.html");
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
            "http://localhost:8000/x",
            "file:///tmp/a.html",
        ] {
            assert_eq!(Url::parse(s).unwrap().to_string(), s);
        }
    }
}
