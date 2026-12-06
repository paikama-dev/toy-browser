# Toy browser guide

This repository builds a small web browser in Rust. Each commit adds one concept. Read the
commits in order (`git log --reverse`), or read the chapters below. Chapter N describes commit N.
The code comments explain each step. They assume that you know Rust, but not browsers.

## Run it

```text
cargo run -- https://example.com
```

Each chapter gives more commands to try. See [glossary.md](glossary.md) for the terms.

## The pipeline

The diagram shows the stages that exist at this commit.

```mermaid
flowchart LR
    url["URL"]
    fetch["fetch: HTTP"]
    term["terminal"]
    url --> fetch
    fetch -->|body| term
```

## Chapters

### 01. Fetch a page over HTTP

A browser starts with a URL, for example `http://example.com/index.html`.
The URL tells the browser how to get the page and where to get it from.
The browser splits the URL into parts: the scheme, the host, the port, and the path.
For an `http` URL, the browser opens a TCP connection to the host and the port.
Then it sends an HTTP request as plain text: a request line, headers, and an empty line.
The server sends back a response: a status line, headers, an empty line, and the body.
The body of a web page is HTML text.
For a `file` URL, there is no server. The browser reads the file from the disk.
In this step, the browser prints the response and stops. It does not open a window.
Real browsers also keep connections open, use HTTP/2 and HTTP/3, and cache responses.

**Read:** `src/url.rs` (how a URL string becomes a `Url`), `src/net.rs` (the request and the response
parser), `src/main.rs` (the output), in this order.

**Try:** `cargo run -- http://example.com`
