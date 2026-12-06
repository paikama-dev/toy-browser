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
    fetch["fetch: HTTP, HTTPS"]
    tok["HTML tokenizer"]
    tree["tree builder: DOM"]
    css["CSS parser"]
    styling["style: match, cascade, compute"]
    layout["layout: boxes"]
    paint["paint: display list"]
    images["image decoder"]
    canvas["canvas: pixels"]
    window["window"]
    png["PNG file"]
    shell["browser shell: address bar, links, history"]
    url --> fetch
    fetch -->|HTML text| tok
    tok -->|tokens| tree
    tree -->|style elements| css
    fetch -->|link elements| css
    tree -->|DOM| styling
    css -->|rules| styling
    styling -->|style tree| layout
    fetch -->|img elements| images
    images -->|pixels and sizes| layout
    layout -->|layout tree| paint
    paint -->|commands| canvas
    canvas -->|frame| window
    canvas -->|frame| png
    window -->|clicks and keys| shell
    shell -->|new URL| url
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

### 02. Open a window and draw the response text

A browser shows the page in a window, so this step opens one.
A GUI program does not run from top to bottom. It waits for events in an event loop.
The `winit` crate owns the event loop and tells the app when the window must be drawn.
The app draws each frame into a canvas: a grid of pixels, one `u32` for each pixel.
The `softbuffer` crate copies the canvas into the frame buffer of the window.
To draw text, the `fontdue` crate rasterizes each character into a glyph bitmap.
Each value in the bitmap is a coverage from 0 to 255.
The canvas uses the coverage as alpha, and blends the text color into the pixels.
The app breaks long lines at spaces, so that each line fits in the window.
On a Retina display, one logical pixel is two physical pixels.
The app multiplies its sizes by the scale factor, so the text stays sharp.
The window shows the raw response body. The HTML tags are still visible.
Real browsers draw with the GPU and shape text with a library such as HarfBuzz.

**Read:** `src/canvas.rs` (glyphs, font metrics, and alpha blending), `src/app.rs` (the event loop, the
redraw, and `wrap`), `src/main.rs` (how the window starts), in this order.

**Try:** `cargo run -- http://example.com`

### 03. Decode chunked response bodies

Many servers do not know the length of a body before they start to send it.
These servers send the header `Transfer-Encoding: chunked` and send the body in parts.
Each part starts with a line that gives its length in hexadecimal.
A part of length 0 ends the body.
Without decoding, the window shows these length lines in the middle of the page text.
The lengths count bytes, not characters. One character can use more than one byte in UTF-8.
So the response parser now works on bytes, and keeps the body as `Vec<u8>`.
`Response::text` changes the bytes into text when the app needs it.
Bytes that are not valid UTF-8 become the replacement character U+FFFD.
Real browsers also decode compressed bodies (gzip, br) and read the `charset` of the page.

**Read:** `src/net.rs` (`parse_response`, `decode_chunked`, and `Response::text`), `src/main.rs` (the
call to `text`), in this order.

**Try:** `cargo test chunk`

### 04. Load https pages

Most web sites use `https://`, not `http://`.
HTTPS puts TLS (Transport Layer Security) between TCP and HTTP.
TLS encrypts the bytes, so other computers on the network cannot read or change them.
At the start, the browser and the server do a TLS handshake.
In the handshake, the server sends a certificate that names the host.
A certificate authority signs the certificate, and the operating system keeps a list of trusted authorities.
The browser checks the signature and the host name. Then both sides agree on keys.
After the handshake, the HTTP text is the same as before.
So one function, `exchange`, sends the request on a plain TCP stream or on a TLS stream.
The `native-tls` crate uses the TLS code of the operating system.
The browser makes one TLS connector and uses it for all https requests.
The default port of `https` is 443. The URL parser also removes the `#fragment` now.

**Read:** `src/url.rs` (`Scheme::Https` and `default_port`), `src/net.rs` (`fetch_http` and `exchange`),
in this order.

**Try:** `cargo run -- https://example.com`

### 05. Follow redirects and resolve relative URLs

A server can tell the browser that a page is at a different URL.
It sends a status of 301, 302, 303, 307, or 308 and a `Location` header with the new URL.
The browser then loads the new URL. This is a redirect.
Many sites redirect `http://` to `https://`, or a short URL to a long one.
The browser follows a chain of redirects, but stops after 10, so a loop cannot run forever.
The `Location` value can be relative, for example `/new-page`.
A relative reference gets its scheme, host, and port from the current URL, the base URL.
`Url::join` follows the rules of RFC 3986 to make a full URL from a reference and a base URL.
A path can contain "." and ".." segments. `remove_dot_segments` removes them.
The response keeps the final URL, and the window title shows it.
Real browsers also change a POST to a GET for some redirects. This browser sends only GET requests.

**Read:** `src/net.rs` (`fetch` and `fetch_once`), `src/url.rs` (`join`, `is_scheme`, and
`remove_dot_segments`), in this order.

**Try:** `cargo run -- http://github.com`

### 06. Parse the full URL authority and encode paths

The authority of a URL can hold more than a host and a port.
It can start with user info, for example `user:pw@`. The browser removes it and does not send it.
An IPv6 address contains ':' characters, so a URL puts it in square brackets: `http://[::1]:8000/`.
An empty port, as in `http://host:/`, means the default port.
Some bytes cannot be in an HTTP request line, for example a space or a byte that is not ASCII.
Percent-encoding writes each such byte as '%' and two hex digits: a space becomes `%20`.
The browser encodes each path, and removes its dot segments, so two forms of one path give one `Url`.
A file path on the disk is not encoded, so the file loader decodes the path first.
A file URL can also name the host `localhost`, and has no query.
`Url::authority` gives the host, and the port if it is not the default port.
The `Host` header and the text form of a URL use it.
A host that does not answer can block the browser for a long time.
So the connect step and each write now also have a timeout of 10 seconds.

**Read:** `src/url.rs` (`parse`, `authority`, `normalize`, `encode`, and `decode`), `src/net.rs` (`connect`
and `fetch_file`), in this order.

**Try:** `printf '<p>Hello</p>' > "/tmp/my page.html"`, then `cargo run -- "file:///tmp/my page.html"`

### 07. Tokenize HTML and show the page text without tags

The window still shows the raw HTML, with all its tags.
To find the text, the browser must first read the HTML syntax.
The tokenizer does this step. It reads the characters and makes a flat list of tokens.
A token is a start tag, an end tag, a run of text, a comment, or the doctype.
A start tag has a name and attributes, for example `<a href="/">`.
Text can contain character references, for example `&amp;` or `&#38;`.
The tokenizer replaces them with their characters.
The content of `<script>` and `<style>` is code, not HTML, so a `<` in it does not start a tag.
The tokenizer never fails. A `<` that does not start a tag is text.
In this step, `main.rs` keeps the text tokens and skips the content of `<script>`, `<style>`, and `<title>`.
The list of tokens does not show which element contains which, so the lines are the lines of the source.
The HTML specification defines the tokenizer as a state machine with about 80 states. This one is smaller.

**Read:** `src/html/tokenizer.rs` (the `Token` type, `tokenize`, and character references), `src/main.rs`
(`text_without_tags`), in this order.

**Try:** `cargo run -- https://example.com`

### 08. Build a DOM tree from the tokens

A page is a tree: the `<body>` contains a `<p>`, and the `<p>` contains text.
The tree builder reads the tokens and makes this tree, the DOM (Document Object Model).
It keeps a stack of open elements. A start tag pushes an element, and an end tag pops it.
When the builder pops an element, the element becomes a child of the element below it on the stack.
Real pages often have errors, and the HTML specification tells how to repair each one.
The builder adds a missing `<html>`, `<head>`, or `<body>`.
Void elements, for example `<br>` and `<img>`, have no end tag and no children.
A new `<p>` or `<li>` closes an open `<p>` or `<li>`.
The DOM has three kinds of node: elements, text, and comments. The document is the root.
Before there is CSS, `visible_text` shows a preview of the page text.
It puts block elements, for example `<p>` and `<li>`, on new lines, and skips `<head>` and `<script>`.
The window title is now the text of `<title>`.
Log lines go to stderr, so the `--dump-dom` output on stdout contains only the tree.

**Read:** `src/html/parser.rs` (the stack and the repair rules), `src/html/dom.rs` (`Node`, `title`, and
`visible_text`), `src/main.rs` (`--dump-dom`), in this order.

**Try:** `cargo run -- --dump-dom https://example.com`

### 09. Parse CSS from style elements

HTML gives the structure of a page. CSS (Cascading Style Sheets) gives its look.
A stylesheet is a list of rules, for example `p.intro { color: red; margin: 0 8px }`.
A rule has selectors before the `{` and declarations in the braces.
A selector tells which elements the rule applies to. A declaration sets one property to a value.
This step reads the CSS in all `<style>` elements of the page and parses it as one stylesheet.
It changes each value into a typed `Value`: a keyword, a length, a percentage, a number, a color, or a string.
CSS has a forgiving error rule. The parser drops a rule with a selector that it does not know.
It drops a declaration that is not valid, and keeps the other declarations of the rule.
So an old browser can skip new CSS features and still use the other rules.
The parser also skips at-rules such as `@media` and `@import`.
The browser does not apply the rules to the page yet. `--dump-css` prints them.

**Read:** `src/css/stylesheet.rs` (rules, selectors, declarations, and values), `src/css/parser.rs` (the three
levels of the parser and the error rules), `src/main.rs` (how the `<style>` text is collected), in this order.

**Try:** `cargo run -- --dump-css https://example.com`

### 10. Add --screenshot to save a frame as PNG

To check the output of the browser, it is useful to save one frame as an image file.
A screen capture tool needs a window and a permission from the operating system.
This browser draws each frame into its own canvas, so it does not need the window to make an image.
The new function `app::render` draws one frame into a canvas of a given size and scale.
The window calls it for each redraw, and `--screenshot` calls it one time.
The screenshot uses a scale of 2, as a Retina display does, so the PNG file is 2048 by 1536 pixels.
PNG is a lossless image format. The file starts with a signature, then it has chunks.
The `IHDR` chunk gives the size and the pixel format, and `IDAT` holds the compressed pixel rows.
The `png` crate writes the chunks.
`screenshot.rs` changes each `0x00RRGGBB` pixel into three bytes: red, green, and blue.
With this option, the browser can run in tests and on a machine with no display.

**Read:** `src/app.rs` (`render`), `src/screenshot.rs` (`save_png`), `src/main.rs` (the `--screenshot`
option), in this order.

**Try:** `cargo run -- --screenshot /tmp/page.png https://example.com`

### 11. Match CSS selectors and compute display

Now the browser applies CSS to the DOM. This stage is called style.
For each element, it finds the rules with a selector that matches the element.
Browsers match a selector from right to left.
For `nav a`, the element must be an `<a>`, and then an ancestor must be a `<nav>`.
When two declarations set the same property, one of them wins. In this step, the later declaration wins.
The browser has its own stylesheet, the user-agent stylesheet `ua.css`, with the default styles.
For example, it gives `<p>` and `<div>` the value `display: block`, and `<head>` the value `display: none`.
The user-agent rules come before the page rules, so a page rule can change a default.
The winning value of `display` becomes a computed value: `Block`, `Inline`, or `None`.
The initial value of `display` is `inline`, so an element without a rule flows in a line with text.
The result is the style tree: each node with its computed style. Elements with `display: none` are not in it.
`visible_text` now uses the style tree, so the line breaks come from CSS and not from a fixed list of tags.

**Read:** `src/style/selector.rs` (right-to-left matching), `src/style/ua.css` (the default display rules),
`src/style/mod.rs` (`style_tree`, `build`, and `cascade`), `src/style/computed.rs` (`compute`), in this order.

**Try:** `cargo run -- --dump-style https://example.com`

### 12. Sort declarations in cascade order

In the last step, the later declaration always won. Real CSS uses a better order, the cascade.
The browser collects all the declarations that apply to an element, and sorts them.
The declaration that sorts last wins. The sort key has four parts, in this order.
First, an `!important` declaration wins over a normal declaration.
Second, the origin: page CSS (the author) wins over the browser defaults (the user agent).
The `style` attribute of an element is a third origin, and it wins over both.
Third, specificity: the selector with more ids wins, then the selector with more classes, then more tags.
So `#main` wins over `.intro`, and `.intro` wins over `p`, in any source order.
Last, the source order: for equal keys, the later declaration wins.
The key is a Rust tuple, `CascadeKey`. Rust compares tuples field by field, so one sort gives the cascade order.
The `hidden` attribute now hides an element, with the same effect as a user-agent rule `display: none`.
The only computed property is still `display`.

**Read:** `src/style/mod.rs` (`Origin`, `CascadeKey`, and `cascade`), `src/css/stylesheet.rs` (`specificity`),
`src/main.rs` (the origin of each stylesheet), in this order.

**Try:** `printf '<style>#a { display: inline } p { display: block }</style><p id=a>One</p><p>Two</p>' > /tmp/cascade.html`, then `cargo run -- --dump-style file:///tmp/cascade.html`

### 13. Compute values and inherit properties

The cascade gives the specified values: the CSS values that won, for example `font-size: 2em`.
Later stages need simple values, for example a font size in pixels. Computing makes them.
`em` is the font size of the element, `rem` is the font size of the root element, and `pt` is 1/72 inch.
So `2em` becomes `32px` when the parent font size is 16px.
A percentage of a width stays a percentage, because only layout knows the width of the container.
Some properties are inherited: if no rule sets them, the element uses the value of its parent.
Text properties such as `color` and `font-size` inherit. Box properties such as `margin` and `border` do not.
A shorthand property sets several longhand properties: `margin: 0 8px` sets the four sides.
The browser expands each shorthand into its longhands before the cascade picks the winners.
A declaration with a value that does not fit the property is dropped, so an earlier valid value stays.
The user-agent stylesheet now has all its rules: heading sizes, margins, bold, italic, and link colors.
The window still shows only the visible text. The next steps use these values to lay out and paint the page.

**Read:** `src/style/computed.rs` (`ComputedStyle`, `inherit`, `expand`, and `compute`), `src/style/ua.css`
(the default styles), `src/style/mod.rs` (how `build` passes the parent style), in this order.

**Try:** `cargo run -- --dump-style https://example.com`

### 14. Lay out block and inline boxes

The style tree tells how each element looks, but not where it goes. Layout computes that.
The input is the style tree and the width of the window. The output is the layout tree: boxes with a position and a size.
Each block box has a content area, then padding, a border, and a margin around it. This is the CSS box model.
Block boxes stack from top to bottom. A block with `width: auto` is as wide as its container, less its edges.
The width goes from parent to child, and the height goes from child to parent. So one tree walk does both.
Two auto margins share the free space, so `margin: 0 auto` puts a box with a fixed width in the center.
The vertical margins of two adjacent blocks collapse: the gap is the larger margin, not the sum.
Text and inline elements flow from left to right in lines. When a word does not fit, a new line starts.
To measure a word, layout adds the advance widths of its glyphs in the correct font face: regular, bold, italic, or bold italic.
All words in a line sit on one baseline, and the line is as tall as its largest font.
When a block holds blocks and text together, layout puts each run of text into an anonymous box.
The window now draws each run of text at its layout position, in black. There is no scrolling yet.

**Read:** `src/layout/mod.rs` (`LayoutBox`, `Line`, and `Fragment`), `src/layout/block.rs` (`compute_width` and
`Stack`), `src/layout/inline.rs` (`LineBuilder`), `src/app.rs` (`render` and `draw_box`), in this order.

**Try:** `cargo run -- --dump-layout https://example.com`

### 15. Paint text from a display list

Layout gives each box a position, but it does not draw. Paint changes the layout tree into pixels.
Paint has two steps. First, it makes a display list: a flat list of drawing commands in paint order.
Then it runs the commands on the canvas. A later command draws over an earlier one.
The list keeps the two steps apart. The first step knows CSS boxes, and the second step knows pixels.
Real browsers use the same split, so they can send the list to another thread or to the GPU.
In this step, the list has only text commands. Each command has a position, a font, and a color.
The text color comes from the computed `color` property, so links are blue and inherited colors work.
The color has an alpha. The canvas multiplies the glyph coverage by this alpha, so text can be partly transparent.
Layout now joins two words into one fragment only when they have the same font and the same color.
`draw` multiplies each position and font size by the scale factor, so the text stays sharp on a Retina display.
Text below the window is not drawn. There is no scrolling yet.

**Read:** `src/paint.rs` (`DisplayCommand`, `build_display_list`, and `draw`), `src/canvas.rs` (the `opacity` of
`draw_text`), `src/layout/inline.rs` (the fragment color), in this order.

**Try:** `cargo run -- --dump-paint https://example.com`

### 16. Paint backgrounds, borders, and underlines

The page now has colors for text, but boxes still have no backgrounds and no borders.
This step adds a second drawing command: fill a rectangle with one color.
Backgrounds, borders, and underlines are all filled rectangles.
For each box, paint adds the background first, then the four borders, then the text, then the child boxes.
A later command draws over an earlier one, so the text shows on top of its background.
The background fills the border box: the content area plus the padding and the border.
Each border side is one rectangle. The top and bottom sides cover the full width, and the left and right sides cover the full height.
An underline is a thin rectangle a little below the baseline, so layout now keeps the baseline of each fragment.
The area outside all boxes also needs a color, the canvas background.
CSS takes it from the `<html>` element, or else from `<body>`. So `body { background: navy }` colors the full window.
`Canvas::fill_rect` rounds the edges to whole pixels, clips the parts outside the canvas, and blends a color that is not opaque.

**Read:** `src/paint.rs` (`paint_box` and `canvas_background`), `src/canvas.rs` (`fill_rect`), `src/layout/mod.rs`
(the paint data in `LayoutBox` and `Fragment`), in this order.

**Try:** `cargo run -- --dump-paint https://example.com`, then `cargo run -- --screenshot /tmp/page.png https://example.com`

### 17. Keep a loaded page and scroll it

Most pages are taller than the window. The window shows one part of the page, the viewport, and the user scrolls to see the rest.
Before this step, `main` ran each stage one time, and the window borrowed the style tree from `main`.
Now a `Page` keeps the result of each stage for one URL: the DOM, the author stylesheet, the style tree, and the last layout.
The style tree now owns a copy of each DOM node without its children, so the page can keep the DOM and the style tree together.
Layout depends on the window width, so the page makes a new layout only when the width changes.
The `Browser` is the shell around the page. It keeps the scroll position and the viewport size, and it renders each frame.
The scroll value is the page y that shows at the top of the viewport. It stays between 0 and the page height less the viewport height.
Scrolling does not change the layout. Paint moves the page up by the scroll value, and skips commands that are fully outside the window.
The window turns the arrow keys, Page Up, Page Down, Space, Home, End, and the mouse wheel into calls to `scroll_by`.
The browser has no window code, so `--screenshot` and the tests can use it too.

**Read:** `src/page.rs` (`Page::load` and `Page::layout`), `src/browser.rs` (`scroll_by` and `render`), `src/paint.rs`
(`offset_y` in `draw`), `src/app.rs` (`key` and `MouseWheel`), in this order.

**Try:** `cargo run -- --screenshot /tmp/scrolled.png --scroll 400 https://en.wikipedia.org/wiki/Web_browser`

### 18. Add an address bar and an error page

A browser needs a way to go to another page. This step adds the chrome: the bar above the page, with an address field.
"Chrome" is the name for the user interface around the web content. The page cannot change it, so the user can trust the address that it shows.
The chrome is not HTML. The browser draws it on the canvas directly, on top of the page, and the page starts below the bar.
A click gives a point. Hit testing finds the control under the point: the address field, the bar, or the page.
The window now tracks the mouse. Over the address field, the cursor becomes an I-beam.
When the address field has focus, keys go to it. Cmd+L or a click gives it focus and selects all the text, so typing replaces the URL.
Enter loads the URL, and Escape stops the edit. Text without a scheme gets `https://`.
Cmd+R loads the current page again.
The window keeps the state of the modifier keys (Cmd, Shift, Option, and Control) from a separate event, and reads it when a key arrives.
When a URL does not load, the browser does not stop. It shows an error page. That page is HTML that the browser makes, and it goes through the same pipeline as a real page.
Each page now keeps its URL after redirects, so the address bar shows the real address.

**Read:** `src/chrome.rs` (`AddressBar`, `hit`, and `draw`), `src/browser.rs` (`click`, `submit_address`, and `load`),
`src/page.rs` (`Page::error`), `src/app.rs` (`key` and `CursorMoved`), in this order.

**Try:** `cargo run -- --screenshot /tmp/error.png http://no-such-host.invalid/`, then open the window with `cargo run`
and press Cmd+L

### 19. Follow links on click

A link is an `<a href="...">` element. A click on its text loads the page at its `href`.
To find the link under the mouse, the browser must connect a point on the screen to an element of the DOM.
The style tree now gives each node the `href` of the nearest `<a>` element that contains it.
Inline layout copies that `href` to each text fragment, and joins two words only when they have the same link.
`LayoutBox::link_at` does the hit test. It finds the line that covers the point, then the fragment that covers it in that line.
The mouse position is in window coordinates. The browser subtracts the chrome height and adds the scroll value, so the point is in page coordinates.
An `href` is often relative, for example `next.html`. The browser resolves it against the URL of the page, then loads the new page.
On each mouse move, the browser does the same hit test. Over a link, the cursor becomes a hand.
The layout dump now shows the link of each fragment after "->".

**Read:** `src/style/mod.rs` (`link` in `build`), `src/layout/mod.rs` (`link_at`), `src/browser.rs` (`click`, `hover`,
and `link_at`), `src/app.rs` (`CursorMoved`), in this order.

**Try:** `cargo run -- --dump-layout https://example.com`, then `cargo run` and click the link

### 20. Go back and forward in history

After a link click, the user often wants to return to the page before. The browser keeps a session history for that.
The history is a list of visited URLs and an index that points to the current entry.
A link click or an address bar entry adds a new entry after the current one. Back and forward only move the index.
A new visit after "back" removes the forward entries, so the history stays one line, not a tree.
A redirect changes the URL of the current entry and does not add an entry. Otherwise "back" would go to the old URL and redirect again.
Reload, back, and forward load a page in the current entry, so the history does not grow.
The chrome now has back and forward buttons at the left of the address field. A button is gray when it has nowhere to go.
Cmd+[ and Cmd+] do the same as the buttons, and the cursor becomes a hand over a button.
This toy keeps only the URL in each entry, so "back" loads the page again from the network.
Real browsers also keep the scroll position and the form data, and sometimes the full page in memory.

**Read:** `src/history.rs` (`visit`, `back`, and `forward`), `src/browser.rs` (`navigate` and `show`),
`src/chrome.rs` (the buttons in `hit` and `draw`), `src/app.rs` (Cmd+[ and Cmd+]), in this order.

**Try:** `cargo run`, click the link, then press Cmd+[ to go back

### 21. Scroll to the #fragment of a URL

A URL can end with a fragment, for example `page.html#history`. The fragment names a part of the page.
Before this step, the browser removed the fragment when it parsed a URL. Now `Url` keeps it in the `fragment` field.
The browser does not send the fragment to the server. It uses the fragment to choose a scroll position.
The fragment names the element that has the same `id` attribute, for example `<h2 id="history">`.
Layout copies the `id` of each element to its block box. `LayoutBox::find_id` returns the top of the box with that id.
The scroll position comes from the layout, and the layout needs the viewport width. So the browser keeps the fragment in `pending_fragment` until the next render.
An empty fragment or `#top` scrolls to the top of the page. An unknown id does not change the scroll position.
A link to `#section` on the same page does not load the page again. `Url::same_document` compares two URLs without their fragments.
Such a link only scrolls, and it does not add a history entry.
A redirect without a fragment keeps the fragment of the request. This follows the HTTP specification.

**Read:** `src/url.rs` (`split_fragment`, `join`, and `same_document`), `src/layout/mod.rs` (`id` and `find_id`),
`src/browser.rs` (`pending_fragment` in `shown`, `click`, and `render`), `src/net.rs` (the redirect loop), in this order.

**Try:** `cargo run -- --screenshot frag.png "https://en.wikipedia.org/wiki/Web_browser#History"`

### 22. Load stylesheets from link elements

Most pages keep their CSS in separate files, so many pages can share one stylesheet.
The page names such a file with `<link rel="stylesheet" href="site.css">`. The `href` is relative to the page URL.
Before this step, the browser read only the text of `<style>` elements. Now `author_css` collects `<style>` and `<link>` elements together.
Document order is important. For two rules with the same specificity, the later rule wins, so the CSS texts join in the order of the elements.
The `rel` attribute is a list of words. Only "stylesheet" loads CSS. An "alternate stylesheet" is off, and an "icon" link is not CSS.
The `media` attribute of a `<link>` names the devices for the stylesheet. This step accepts "all", "screen", or no value, and skips "print".
A page can link many files. Each request spends most of its time waiting for the network, so the browser fetches the files at the same time.
`net::parallel_map` runs the fetches on a small number of threads, and returns the results in the order of the input.
A stylesheet that does not load, or that gives a status other than 200, adds nothing. The page then uses the other CSS.
An error page does not fetch linked files.

**Read:** `src/page.rs` (`build` and `author_css`), `src/net.rs` (`parallel_map`), `src/html/dom.rs` (`find_all` with
a list of tags), in this order.

**Try:** `cargo run -- --dump-css https://news.ycombinator.com`

### 23. Apply media queries to style and link elements

One page can have different styles for different devices. A media query in the `media` attribute selects the device.
An example is `<link rel="stylesheet" href="phone.css" media="screen and (max-width: 600px)">`.
A media type names a kind of device: `screen` for a display, `print` for paper. `all` names all devices.
A media feature tests one property of the device in parentheses, for example `(min-width: 48em)`.
A comma means "or": the list matches if one query matches. "and" joins parts: all parts must match.
`not` inverts the full query. `only` has no effect, because it only hid the query from old browsers.
The new module `style/media.rs` reads the list and returns true or false for a window width.
A length in a query uses the initial font size for `em`, because a query has no element. `media_px` in `computed.rs` does this conversion.
The page gets its style one time, when it loads. So the query uses the start width of the window, and a resize does not change it.
The check now applies to `<style>` elements too, and it replaces the simple word check of the step before.
This toy reads only the `media` attribute. Real browsers also read `@media` blocks inside a stylesheet.

**Read:** `src/style/media.rs` (`media_matches` and `part_matches`), `src/style/computed.rs` (`media_px`),
`src/page.rs` (the media check in `author_css`), in this order.

**Try:** `cargo test media_queries`

### 24. Load, lay out, and draw images

An `<img src="logo.png">` element shows a picture from a separate file. Its content comes from outside the document, so HTML calls it a replaced element.
An image file is compressed. The browser must decode it into a grid of pixels before it can draw it. The `image` crate decodes PNG, JPEG, GIF, and WebP.
`Image` keeps each pixel as `0xAARRGGBB`. The alpha channel lets the page background show through transparent parts.
After the style stage, `load_images` collects the `src` URLs of all shown images. It fetches and decodes them with `net::parallel_map`.
Each image loads one time, also when the page shows it many times. The page puts the decoded image on the styled node.
Layout must know the size of an image before it can place it. One image pixel is one CSS pixel. CSS `width`, `height`, and `max-width` change the size.
The HTML `width` and `height` attributes apply when CSS gives no value.
If only the width or only the height is given, the other side keeps the shape (aspect ratio) of the image.
Inline layout places an image like one large word. Its bottom sits on the baseline, and a tall image makes the line taller.
An image that does not load shows its `alt` text. An image inside `<a>` is a link too.
Paint adds an `Image` display command. `Canvas::draw_image` scales the image to its rectangle and blends each pixel by its alpha.

**Read:** `src/images.rs` (`Image::decode`), `src/page.rs` (`load_images`), `src/layout/inline.rs` (`add_image` and
`image_size`), `src/paint.rs` (the `Image` command), `src/canvas.rs` (`draw_image`), in this order.

**Try:** `cargo run -- --screenshot cat.png https://en.wikipedia.org/wiki/Cat`

### 25. Turn presentational HTML attributes into CSS

Before CSS, HTML had attributes that set style, for example `<td bgcolor="#f60" width="50%" align="center">`.
Browsers still support them, and many old pages use them. The HTML specification calls them presentational hints.
`presentational_hints` turns these attributes into CSS text, and the CSS parser reads it. So the rest of the style stage needs no change.
Hints act like author rules with specificity 0 that come before all author stylesheets. So any page rule wins over a hint.
`bgcolor` sets the background color, and `<font color>` and `<body text>` set the text color.
`width` and `height` apply only to the elements that HTML lists for them. `html_length` turns "50" into "50px" and keeps "50%".
`align` aligns the text. On a table, `align="center"` centers the table box with auto margins.
Color attributes use the legacy color rules. `legacy_color` reads values that are not CSS colors, for example `ff6600` without '#'.
`<table border>` draws a border around the table and around each cell. `cellpadding` gives each cell its padding.
The image size code now reads only the style, because the `width` and `height` attributes of `<img>` are hints too.
Tables still lay out as blocks in this step, so the cells stack from top to bottom.

**Read:** `src/style/mod.rs` (`presentational_hints`, `html_length`, `legacy_color`, `table_border`, and the hints in
`cascade`), `src/layout/inline.rs` (`image_size`), in this order.

**Try:** `cargo run -- --dump-style https://news.ycombinator.com`

### 26. Lay out tables

A table puts cells side by side in rows, and all cells of one column get one width. Old pages also use tables to arrange the full page.
The user-agent stylesheet now gives `<table>`, `<tr>`, and `<td>` the display values `table`, `table-row`, and `table-cell`.
Block layout sends a box with `display: table` to `table.rs`. `<thead>`, `<tbody>`, and `<tfoot>` only hold rows.
The hard part is the column widths. The browser must know how wide the content of each cell wants to be before it can choose them.
For each cell it measures two widths. The min-content width is the widest word or image. The max-content width is the content with no line breaks.
To measure, layout lays out the cell in a special mode (`Measure`). In this mode, a percentage width counts as `auto`, and a percentage margin or padding as 0.
Each column gets the largest widths of its cells. If the max-content widths fit, the columns get them. If not, each column gets its min-content width and a part of the space that is left.
A table with `width: auto` is only as wide as its content needs. This is shrink-to-fit, and it is different from a block.
Each row is as high as its highest cell, so the backgrounds of a row line up. `colspan` lets a cell cover more than one column.
All layout functions now get a `Ctx` with the fonts, the measuring mode, and a cache of cell widths.
Without the cache, each level of nested tables doubles the layout work. `new_box` makes the box for blocks, tables, and cells.

**Read:** `src/layout/table.rs` (`layout_table`, `cell_widths`, and `column_widths`), `src/layout/mod.rs` (`Ctx` and
`Measure`), `src/layout/block.rs` (`new_box` and `layout_cell`), `src/style/ua.css` (the table rules), in this order.

**Try:** `cargo run -- --screenshot hn.png https://news.ycombinator.com`
