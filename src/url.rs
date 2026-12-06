//! URL parsing.
//!
//! A browser starts with a URL. This module splits a URL string into its parts:
//! scheme, host, port, and path. The network code uses these parts to open a
//! connection and to send the request.
//!
//! ```text
//! input:  "https://example.com:8443/docs/a.html?q=rust#intro"   (a string)
//! output: Url { scheme: Https, host: "example.com", port: 8443,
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
//! use: `http` and `https` load from a server, `file` loads from the local disk.
//! Scheme names are not case-sensitive, so "HTTP" and "http" are the same.
//!
//! Authority. The authority is the part between "//" and the next '/', '?', or '#'.
//! It holds the host and an optional port. The host is a domain
//! name, for example `example.com`, or an IP address. Host names are not case-sensitive.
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
//! heading. The browser does not send it to the server. This toy removes it from the URL.
//!
//! Real browsers use the full URL Standard parser. It also handles more schemes,
//! internationalized domain names (punycode), and many error cases.
//!
//! File URLs. A `file://` URL names a file on the local disk: `file:///tmp/a.html`.
//! The host is empty, so the path starts after the third '/'.

/// The protocols that the browser can load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
#[derive(Debug, Clone, PartialEq, Eq)]
/// A parsed URL, for example `https://example.com:8443/index.html`.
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
    /// Parses a full URL string. Returns an error message if the URL is not valid.
    ///
    /// ```text
    /// "http://Example.com"            -> http, host "example.com", port 80, path "/"
    /// "http://localhost:8000/a?q=1"   -> http, host "localhost", port 8000, path "/a?q=1"
    /// "file:///tmp/a.html"            -> file, host "", port 0, path "/tmp/a.html"
    /// ```
    ///
    /// Errors: no "://", a scheme other than http, https, or file, a port that is not a
    /// number from 0 to 65535, or an empty host.
    pub fn parse(input: &str) -> Result<Url, String> {
        // Spaces around the URL are not part of it.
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
        // part of the fragment. The browser does not send the fragment to the server.
        let rest = rest.split('#').next().unwrap_or("");

        if scheme == Scheme::File {
            // The path is all the text after "file://": "file:///tmp/a.html" gives "/tmp/a.html".
            return Ok(Url {
                scheme,
                host: String::new(),
                port: 0,
                path: rest.to_string(),
            });
        }

        // The path starts at the first '/'. If there is no '/', the path is "/".
        // A '?' also ends the authority: "http://a.com?q=1" has the path "/?q=1".
        let (authority, path) = match rest.find(['/', '?']) {
            Some(i) if rest[i..].starts_with('?') => (&rest[..i], format!("/{}", &rest[i..])),
            Some(i) => (&rest[..i], rest[i..].to_string()),
            None => (rest, "/".to_string()),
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
            // No port: use the default port of the scheme.
            None => (authority, scheme.default_port()),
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
            path,
        })
    }
}

/// Writes the URL in its text form, for example `http://localhost:8000/a?q=1`.
/// The log lines and the window title show this form.
impl std::fmt::Display for Url {
    /// Writes scheme, "://", host, the port if it is not the default port, and path (with
    /// query).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let scheme = self.scheme.name();
        match self.scheme {
            // A file URL has no host and no port.
            Scheme::File => write!(f, "file://{}", self.path),
            // The URL spec omits a default port when it writes a URL, so "http://a.com:80/"
            // becomes "http://a.com/".
            _ if self.port == self.scheme.default_port() => {
                write!(f, "{scheme}://{}{}", self.host, self.path)
            }
            _ => write!(f, "{scheme}://{}:{}{}", self.host, self.port, self.path),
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

    // An https URL without a port uses port 443, the default port for TLS.
    #[test]
    fn https_default_port() {
        let url = Url::parse("https://example.com/a").unwrap();
        assert_eq!(url.scheme, Scheme::Https);
        assert_eq!(url.port, 443);
    }

    // All parts of a full URL go to the correct field. The query stays in the path, and
    // the fragment is removed.
    #[test]
    fn http_with_port_path_query_and_fragment() {
        let url = Url::parse("http://localhost:8000/a/b.html?q=1#top").unwrap();
        assert_eq!(url.host, "localhost");
        assert_eq!(url.port, 8000);
        assert_eq!(url.path, "/a/b.html?q=1");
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
}
