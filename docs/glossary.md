# Glossary

The terms that the code comments and the chapters use.

- **Advance width**: the distance from the start of one glyph to the start of the next glyph.
- **Alpha blending**: mixing a color into a pixel with an alpha: `new = (fg * a + bg * (255 - a)) / 255`.
- **Alpha**: the opacity of a color, from 0 (fully transparent) to 255 (fully opaque).
- **Ascent**: the distance from the top of a line to its baseline.
- **Baseline**: the line that the letters of a text line sit on.
- **Body**: the bytes after the empty line of a response, for example the HTML text of a page.
- **Coverage**: how much of a pixel is inside a glyph, from 0 (empty) to 255 (full ink).
- **Device scale factor**: the number of physical pixels in one logical pixel, for example 2 on a Retina display.
- **DNS**: the Domain Name System. It changes a host name into IP addresses.
- **Event loop**: a loop that waits for an event, handles it, and waits again. Each GUI program has one.
- **File URL**: a URL with the `file` scheme, for example `file:///tmp/a.html`. It names a file on the local disk.
- **Frame buffer**: the memory that holds the pixels of one frame, row by row from the top-left corner.
- **Frame**: one full picture of the window contents.
- **Glyph**: the picture of one character in a font.
- **Header**: one `Name: value` line in a request or a response. Header names are not case-sensitive.
- **Host**: the name or the IP address of the server, for example `example.com`.
- **HTTP**: the Hypertext Transfer Protocol. A text protocol on top of TCP: the browser sends one request, and the server sends one response.
- **Line height**: the distance from one baseline to the next.
- **Line wrapping**: breaking a long line of text into lines that fit in a width.
- **Logical pixel**: a unit of size that is the same on each display. A logical pixel is also called a CSS pixel.
- **Path**: the part of a URL that names a resource on the server, for example `/docs/a.html`.
- **Physical pixel**: one dot of the display.
- **Pixel format**: the layout of one pixel in memory. This browser uses `0x00RRGGBB` in one `u32`.
- **Port**: a number from 0 to 65535 that selects one program on the server. The default port of `http` is 80.
- **Query**: the part of a URL after '?' that gives parameters, for example `?q=rust`.
- **Rasterize**: to change the outlines of a glyph into pixels.
- **Redraw request**: a request to the operating system for a new frame. The system sends `RedrawRequested` when it is time to draw.
- **Request line**: the first line of an HTTP request, for example `GET /index.html HTTP/1.1`.
- **Scheme**: the part of a URL before "://". It selects the protocol, for example `http` or `file`.
- **Status code**: the number in the status line. 2xx is success, 3xx is a redirect, 4xx and 5xx are errors.
- **Status line**: the first line of an HTTP response, for example `HTTP/1.1 200 OK`.
- **TCP**: the Transmission Control Protocol. It gives a reliable stream of bytes between two programs.
- **Timeout**: a time limit for a network step. A step that takes longer fails with an error.
- **URL**: the address of a resource, for example `http://example.com:8080/a.html?q=1`.
- **Window surface**: the rectangle of pixels that a window shows. The program writes the pixels and presents them.
