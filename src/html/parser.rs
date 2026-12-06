//! HTML tree builder: the second step of HTML parsing.
//!
//! The tree builder reads tokens and makes the DOM tree. It keeps a stack of
//! open elements. A start tag pushes a new element on the stack. An end tag
//! pops elements from the stack. When an element is popped, it becomes a
//! child of the element below it.
//!
//! ```text
//! tokens:  <div> <p> "Hi" </p> </div>
//!
//! stack after each token:
//!   <div>      [document, div]
//!   <p>        [document, div, p]
//!   "Hi"       [document, div, p("Hi")]
//!   </p>       [document, div(p)]          p is now a child of div
//!   </div>     [document(div)]
//! ```
//!
//! A real browser keeps all nodes in the tree from the start, and the stack holds references to them.
//! This toy keeps each open element on the stack itself. An element moves into its parent when it closes.
//! Rust ownership is simpler that way: each node has one owner at all times.
//!
//! Real pages often have errors, and a browser must show them anyway. The
//! HTML specification tells how to fix each error, so all browsers make the
//! same tree. This builder uses some of those rules:
//!
//! - It adds `<html>`, `<head>`, and `<body>` if the page does not have them.
//! - Void elements (`<br>`, `<img>`, `<meta>`, ...) have no end tag and no children.
//! - Some start tags close an open element. For example, `<p>` closes an open
//!   `<p>`, and `<li>` closes an open `<li>`.
//! - An end tag with no matching open element is ignored.
//!
//! Implied end tags. HTML lets an author leave out many end tags. `<li>one<li>two` is a valid list with
//! two items, because a new `<li>` closes the open `<li>`. The same rule applies to `<p>`, `<dt>`, `<dd>`,
//! `<tr>`, `<td>`, `<th>`, and `<option>`.
//!
//! Misnested tags. In `<b><i>x</b>`, the `</b>` closes the `<i>` too. The real specification has the
//! "adoption agency algorithm", which also opens a new `<i>` after the `</b>`. This toy does not.
//!
//! The builder uses "insertion modes" to know where in the page it is.
//! The specification has 23 modes. We use 5.
//!
//! This toy leaves out tables with misplaced content ("foster parenting"), forms, templates, frames, and
//! foreign content (SVG and MathML elements in the HTML namespace).

use super::dom::Node;
use super::tokenizer::{Token, is_html_whitespace, tokenize};

/// Elements that never have content or an end tag.
///
/// The tree builder adds a void element to the current node and does not push it on the stack. So
/// `<p>a<br>b</p>` gives a `<p>` with three children: "a", `<br>`, and "b".
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

/// Start tags that close an open `<p>`. A paragraph cannot contain these elements.
///
/// These are block-level elements. So `<p>text<div>box</div>` gives a `<p>` and a `<div>` side by side,
/// not a `<div>` in the `<p>`.
const CLOSES_P: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "div",
    "dl",
    "fieldset",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
];

/// Elements that are allowed in `<head>`.
///
/// Any other start tag in the head ends the head and starts the body.
const HEAD_TAGS: &[&str] = &[
    "base", "link", "meta", "noscript", "script", "style", "template", "title",
];

/// An insertion mode: the part of the document that the tree builder is in.
///
/// The same token has a different effect in each mode. For example, text in `InHead` goes into a
/// `<title>`, but text in `InBody` is page content.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    /// Before `<html>`.
    Initial,
    /// After `<html>`, before `<head>`.
    BeforeHead,
    /// In `<head>`.
    InHead,
    /// After `</head>`, before `<body>`.
    AfterHead,
    /// In `<body>`. Most of the page.
    InBody,
}

/// Parses an HTML document into a DOM tree.
///
/// This function never fails. Each input gives a document with `<html>`, `<head>`, and `<body>`.
pub fn parse(input: &str) -> Node {
    // The stack starts with the document node. It stays at `stack[0]` until `finish`.
    let mut builder = TreeBuilder {
        stack: vec![Node {
            kind: super::dom::NodeKind::Document,
            children: Vec::new(),
        }],
        mode: Mode::Initial,
    };
    // Stage 1 makes all the tokens. Stage 2 reads them one at a time.
    for token in tokenize(input) {
        builder.process(token);
    }
    builder.finish()
}

/// The state of the tree builder while it reads tokens.
struct TreeBuilder {
    /// The open elements. `stack[0]` is the document. The last item is the "current node".
    stack: Vec<Node>,
    /// The current insertion mode.
    mode: Mode,
}

impl TreeBuilder {
    /// Handles one token in the current insertion mode.
    ///
    /// In the modes before `InBody`, a token that does not fit adds the missing element (`<html>`,
    /// `<head>`, or `<body>`), changes the mode, and then calls `process` again with the same token.
    /// The HTML specification calls this "reprocess the token".
    fn process(&mut self, token: Token) {
        // Comments go in the current node in all modes.
        if let Token::Comment(c) = token {
            self.append(Node::comment(c));
            return;
        }
        // The doctype tells old browsers which mode to use. We ignore it.
        if let Token::Doctype(_) = token {
            return;
        }
        // Whitespace between tags before <body> is not content.
        if self.mode != Mode::InBody && is_whitespace_text(&token) && self.current_tag() != "title"
        {
            return;
        }

        match self.mode {
            // Before `<html>`: an `<html>` tag gives the root element with its attributes.
            Mode::Initial => match token {
                Token::StartTag {
                    name, attributes, ..
                } if name == "html" => {
                    self.push(Node::element("html", attributes));
                    self.mode = Mode::BeforeHead;
                }
                // Any other token: add an `<html>` with no attributes, then reprocess the token.
                _ => {
                    self.push(Node::element("html", Vec::new()));
                    self.mode = Mode::BeforeHead;
                    self.process(token);
                }
            },

            // Before `<head>`: a `<head>` tag opens the head.
            Mode::BeforeHead => match token {
                Token::StartTag {
                    name, attributes, ..
                } if name == "head" => {
                    self.push(Node::element("head", attributes));
                    self.mode = Mode::InHead;
                }
                // Any other token: add an empty `<head>`, then reprocess the token.
                _ => {
                    self.push(Node::element("head", Vec::new()));
                    self.mode = Mode::InHead;
                    self.process(token);
                }
            },

            // In `<head>`: metadata elements go here. Anything else ends the head.
            Mode::InHead => match token {
                Token::StartTag {
                    ref name,
                    ref attributes,
                    self_closing,
                } if HEAD_TAGS.contains(&name.as_str()) => {
                    let node = Node::element(name, attributes.clone());
                    // `<meta>` and `<link>` are void, so they have no children and do not go on the stack.
                    if VOID.contains(&name.as_str()) || self_closing {
                        self.append(node);
                    } else {
                        self.push(node);
                    }
                }
                // Text in <title>, <style>, or <script>.
                Token::Text(t) if self.current_tag() != "head" => self.append_text(&t),
                Token::EndTag { ref name } if name == "head" => {
                    self.pop_through("head");
                    self.mode = Mode::AfterHead;
                }
                // `</title>`, `</style>`, or `</script>` closes the open head element.
                Token::EndTag { ref name } if *name == self.current_tag() => self.pop(),
                // Any other token means that the head is done.
                _ => {
                    self.pop_through("head");
                    self.mode = Mode::AfterHead;
                    self.process(token);
                }
            },

            // After `</head>`: a `<body>` tag opens the body.
            Mode::AfterHead => match token {
                Token::StartTag {
                    name, attributes, ..
                } if name == "body" => {
                    self.push(Node::element("body", attributes));
                    self.mode = Mode::InBody;
                }
                // Any other token: add a `<body>`, then reprocess the token.
                _ => {
                    self.push(Node::element("body", Vec::new()));
                    self.mode = Mode::InBody;
                    self.process(token);
                }
            },

            Mode::InBody => self.in_body(token),
        }
    }

    /// Handles one token in the `InBody` mode. Most of the page goes through this method.
    fn in_body(&mut self, token: Token) {
        match token {
            // Text, also whitespace-only text, is content in the body.
            Token::Text(t) => self.append_text(&t),

            Token::StartTag {
                name,
                attributes,
                self_closing,
            } => {
                // A second <html>, <head>, or <body> is an error. The specification
                // copies its attributes to the first element. We ignore it.
                if matches!(name.as_str(), "html" | "head" | "body") {
                    return;
                }
                // Close the open elements that cannot contain the new element (implied end tags).
                self.close_implied(&name);

                let node = Node::element(&name, attributes);
                // The specification ignores "/>" on HTML elements: `<div/>` is an open div.
                // We accept it on all elements. Then inline <svg> with `<path/>` makes a good tree.
                if VOID.contains(&name.as_str()) || self_closing {
                    self.append(node);
                } else {
                    self.push(node);
                }
            }

            Token::EndTag { name } => {
                // Content after </body> or </html> still goes in <body>.
                if matches!(name.as_str(), "html" | "body") {
                    return;
                }
                // Close the matching open element and all elements above it on the stack.
                // An end tag with no matching open element is an error, and the builder ignores it.
                if let Some(index) = self.find_open(&[&name], &[]) {
                    self.pop_to(index);
                }
            }

            // Comments and the doctype are handled in `process`. `finish` closes the elements at Eof.
            Token::Eof | Token::Comment(_) | Token::Doctype(_) => {}
        }
    }

    /// Closes the elements that the start tag `name` cannot be inside.
    ///
    /// For example, at `<li>` with the stack `[.., ul, li, b]`, this pops `b` and `li`. Then the new
    /// `<li>` becomes a sibling of the old one.
    fn close_implied(&mut self, name: &str) {
        // A block element closes an open paragraph.
        if CLOSES_P.contains(&name)
            && let Some(i) = self.find_open(&["p"], &[])
        {
            self.pop_to(i);
        }
        // Each pair: the tags to close, and the tags that stop the search.
        // For example, a new <li> closes an open <li>, but not an <li> outside the current list.
        let (close, stop): (&[&str], &[&str]) = match name {
            "li" => (&["li"], &["ul", "ol"]),
            "dt" | "dd" => (&["dt", "dd"], &["dl"]),
            // A new row closes the open row and its open cell.
            "tr" => (&["tr", "td", "th"], &["table"]),
            "td" | "th" => (&["td", "th"], &["tr", "table"]),
            "option" => (&["option"], &["select"]),
            _ => return,
        };
        if let Some(i) = self.find_open(close, stop) {
            self.pop_to(i);
        }
    }

    /// Searches the stack from the top for an element in `names`.
    /// The search stops at an element in `stop`, and always at `<body>`.
    /// Returns the stack index of the element.
    ///
    /// The stop list is a simple form of the "scope" rules of the HTML specification. A list item in a
    /// nested list must not close a list item in the outer list.
    fn find_open(&self, names: &[&str], stop: &[&str]) -> Option<usize> {
        for (i, node) in self.stack.iter().enumerate().rev() {
            // The document node has no tag. `?` stops the search there.
            let tag = node.tag()?;
            if names.contains(&tag) {
                return Some(i);
            }
            if stop.contains(&tag) || tag == "body" {
                return None;
            }
        }
        None
    }

    /// Returns the tag name of the current node, or "" for the document node.
    fn current_tag(&self) -> &str {
        self.stack.last().and_then(Node::tag).unwrap_or("")
    }

    /// Opens `node`: it becomes the current node. Its children come from the next tokens.
    fn push(&mut self, node: Node) {
        self.stack.push(node);
    }

    /// Adds `node` as the last child of the current node.
    fn append(&mut self, node: Node) {
        self.stack
            .last_mut()
            .expect("the document is always on the stack")
            .children
            .push(node);
    }

    /// Adds text to the current node. Text that follows text joins the same node.
    ///
    /// Two text tokens can come one after the other, for example with an ignored end tag between them.
    /// So `x</span>y` gives one text node "xy".
    fn append_text(&mut self, text: &str) {
        let current = self
            .stack
            .last_mut()
            .expect("the document is always on the stack");
        // If the last child is already a text node, add the text to it.
        if let Some(Node {
            kind: super::dom::NodeKind::Text(last),
            ..
        }) = current.children.last_mut()
        {
            last.push_str(text);
        } else {
            current.children.push(Node::text(text.to_string()));
        }
    }

    /// Removes the current node from the stack and adds it to its parent.
    ///
    /// The document node never pops, because it has no parent.
    fn pop(&mut self) {
        if self.stack.len() > 1 {
            let node = self.stack.pop().expect("stack has more than one node");
            self.append(node);
        }
    }

    /// Pops nodes until the stack has `index` nodes. Then `stack[index]` is closed.
    ///
    /// `index.max(1)` keeps the document node on the stack.
    fn pop_to(&mut self, index: usize) {
        while self.stack.len() > index.max(1) {
            self.pop();
        }
    }

    /// Pops nodes up to and including the open element `tag`.
    ///
    /// If `tag` is not open, nothing changes.
    fn pop_through(&mut self, tag: &str) {
        if let Some(i) = self.stack.iter().rposition(|n| n.tag() == Some(tag)) {
            self.pop_to(i);
        }
    }

    /// Closes all open elements and returns the document.
    ///
    /// At the end of the input, all elements that are still open close. So a missing `</body>` or
    /// `</html>` is not a problem.
    fn finish(mut self) -> Node {
        self.pop_to(1);
        self.stack
            .pop()
            .expect("the document is always on the stack")
    }
}

/// Returns true if `token` is text that has only HTML whitespace.
fn is_whitespace_text(token: &Token) -> bool {
    matches!(token, Token::Text(t) if t.chars().all(is_html_whitespace))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parses `html` and returns the dump without the first line ("#document").
    fn tree(html: &str) -> String {
        let dump = parse(html).dump();
        dump.split_once('\n').unwrap().1.to_string()
    }

    // A correct document gives the expected tree. Whitespace before <body> is dropped, but not in it.
    #[test]
    fn full_document() {
        let html = "<!doctype html>\n<html lang=en>\n<head>\n<title>T</title>\n</head>\n\
                    <body>\n<p>Hi</p>\n</body>\n</html>\n";
        assert_eq!(
            tree(html),
            r#"  <html lang="en">
    <head>
      <title>
        "T"
    <body>
      "\n"
      <p>
        "Hi"
      "\n\n\n"
"#
        );
    }

    // Error recovery: the builder adds the missing <html>, <head>, and <body>, also for empty input.
    #[test]
    fn adds_missing_html_head_body() {
        assert_eq!(
            tree("Hello"),
            r#"  <html>
    <head>
    <body>
      "Hello"
"#
        );
        assert_eq!(tree(""), "  <html>\n    <head>\n    <body>\n");
    }

    // Head elements go in an implied <head>, and the first body element starts the body.
    #[test]
    fn head_elements_without_head_tag() {
        assert_eq!(
            tree("<meta charset=utf-8><title>T</title><p>x"),
            r#"  <html>
    <head>
      <meta charset="utf-8">
      <title>
        "T"
    <body>
      <p>
        "x"
"#
        );
    }

    // Void elements do not go on the stack, so the text after them stays in the <p>.
    #[test]
    fn void_elements_have_no_children() {
        assert_eq!(
            tree("<p>a<br>b<img src=x.png>c</p>"),
            r#"  <html>
    <head>
    <body>
      <p>
        "a"
        <br>
        "b"
        <img src="x.png">
        "c"
"#
        );
    }

    // Implied end tags: a <p> or a <div> closes the open <p>.
    #[test]
    fn p_closes_p_and_div_closes_p() {
        assert_eq!(
            tree("<p>one<p>two<div>three</div>"),
            r#"  <html>
    <head>
    <body>
      <p>
        "one"
      <p>
        "two"
      <div>
        "three"
"#
        );
    }

    // An <li> closes an <li> only in its own list. The stop list protects the outer list.
    #[test]
    fn li_closes_li_in_same_list_only() {
        assert_eq!(
            tree("<ul><li>a<ul><li>b</ul><li>c</ul>"),
            r#"  <html>
    <head>
    <body>
      <ul>
        <li>
          "a"
          <ul>
            <li>
              "b"
        <li>
          "c"
"#
        );
    }

    // `</div>` closes the open <b> too, and `</span>` with no open <span> is ignored.
    #[test]
    fn end_tag_closes_inner_elements_and_unknown_end_tag_is_ignored() {
        assert_eq!(
            tree("<div><b>x</span>y</div>z"),
            r#"  <html>
    <head>
    <body>
      <div>
        <b>
          "xy"
      "z"
"#
        );
    }

    // Text after `</body></html>` still goes in the body, as in real browsers.
    #[test]
    fn content_after_body_end_stays_in_body() {
        assert_eq!(
            tree("<body>a</body></html>b"),
            "  <html>\n    <head>\n    <body>\n      \"ab\"\n"
        );
    }

    // A comment before <html> is a child of the document. A <script> goes in the implied <head>.
    #[test]
    fn script_and_comment() {
        assert_eq!(
            tree("<!--c--><script>a<b</script>"),
            r#"  <!--c-->
  <html>
    <head>
      <script>
        "a<b"
    <body>
"#
        );
    }

    // The window title has its whitespace collapsed and trimmed. The visible text skips `<title>`
    // and `<style>`, and puts each block element and each `<br>` on a new line.
    #[test]
    fn title_and_visible_text() {
        let doc = parse(
            "<title> My\n  Page </title><style>p{}</style>\
             <h1>Head</h1><p>One   two\nthree<br>four</p><ul><li>a<li>b</ul>",
        );
        assert_eq!(doc.title().as_deref(), Some("My Page"));
        assert_eq!(doc.visible_text(), "Head\nOne two three\nfour\na\nb");
    }
}
