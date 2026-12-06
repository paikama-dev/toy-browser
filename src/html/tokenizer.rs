//! HTML tokenizer: the first step of HTML parsing.
//!
//! The tokenizer reads characters and makes a flat list of tokens:
//!
//! ```text
//! <p class=intro>Hi &amp; bye</p>
//!
//! StartTag { name: "p", attributes: [("class", "intro")] }
//! Text("Hi & bye")
//! EndTag { name: "p" }
//! ```
//!
//! A token is one unit of HTML syntax: a start tag, an end tag, a run of text, a comment, or a doctype.
//! The list of tokens is flat. It does not show which element contains which.
//!
//! The tokenizer does not know about the tree. It finds the units of syntax only. In this step,
//! `main.rs` keeps the text tokens and drops the other tokens, so the window shows the page text.
//!
//! The HTML specification defines the tokenizer as a state machine with about
//! 80 states. This version is smaller, but it handles the same main cases:
//! tags, attributes, comments, doctype, character references (`&amp;`), and
//! the special elements whose content is not HTML (`<script>`, `<style>`).
//!
//! Tags and attributes. A start tag has a name and a list of attributes. An attribute value can be in
//! double quotes, in single quotes, or have no quotes. Tag names and attribute names are not
//! case-sensitive, so the tokenizer changes them to lowercase.
//!
//! Comments and doctype. `<!-- ... -->` is a comment. `<!doctype html>` is the doctype. Other forms that
//! start with `<!` or `<?` become comments too, because the HTML specification calls them "bogus comments".
//!
//! Character references. The characters `<` and `&` have a special meaning in HTML. To write them as text,
//! an author writes a character reference: `&lt;`, `&amp;`, `&#38;` (decimal), or `&#x26;` (hexadecimal).
//! The tokenizer replaces each reference with its character.
//!
//! Raw text elements. The content of `<script>` and `<style>` is JavaScript or CSS, not HTML. In that
//! content a `<` does not start a tag. Only the full end tag (`</script>` followed by whitespace, `/`, or
//! `>`) ends the element. `<title>` and `<textarea>` are similar, but their character references are
//! decoded.
//!
//! Error recovery. The tokenizer never fails. Each input gives a list of tokens. A `<` that does not start
//! a tag is text. A tag or comment with no end at the end of the input takes all the remaining characters.

/// One unit of HTML.
#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    /// `<!doctype html>`. The value is the text after "doctype", trimmed and in lowercase ("html").
    Doctype(String),
    /// An opening tag, for example `<a href="/x">`.
    StartTag {
        /// The tag name in lowercase, for example "a".
        name: String,
        /// The (name, value) pairs in source order. Names are in lowercase. An attribute with no
        /// value, for example `hidden`, has an empty value.
        attributes: Vec<(String, String)>,
        /// The tag ends with `/>`, for example `<br/>`.
        self_closing: bool,
    },
    /// A closing tag, for example `</a>`.
    EndTag {
        /// The tag name in lowercase, for example "a".
        name: String,
    },
    /// A run of characters between tags, with character references decoded.
    Text(String),
    /// `<!-- content -->`. The value is the content between the markers.
    Comment(String),
    /// The end of the input. It is always the last token.
    Eof,
}

/// Elements whose content is text, not HTML. In `<script>if (a < b)</script>`,
/// the `<` does not start a tag.
const RAW_TEXT: &[&str] = &["script", "style"];
/// Like `RAW_TEXT`, but character references are decoded. `<title>A &amp; B</title>` gives "A & B".
const ESCAPABLE_RAW_TEXT: &[&str] = &["title", "textarea"];

/// Splits `input` into tokens. The last token is always `Token::Eof`.
///
/// This function never fails. Each string, also a string that is not valid HTML, gives a list of tokens.
pub fn tokenize(input: &str) -> Vec<Token> {
    // A `Vec<char>` lets the tokenizer look ahead by index. A `&str` index counts bytes, not characters.
    let mut t = Tokenizer {
        chars: input.chars().collect(),
        pos: 0,
        text: String::new(),
        tokens: Vec::new(),
    };
    t.run();
    t.tokens
}

/// The state of one tokenizer run.
struct Tokenizer {
    /// All the input characters.
    chars: Vec<char>,
    /// The index in `chars` of the next character to read.
    pos: usize,
    /// Text characters that are not yet in a token.
    text: String,
    /// The tokens made so far, in source order.
    tokens: Vec<Token>,
}

impl Tokenizer {
    /// Reads all the input and fills `tokens`. Ends with `Token::Eof`.
    ///
    /// Each loop step looks at the next character. Text goes into `text`. A `<` starts a tag, a comment,
    /// or a doctype, and the matching method reads it.
    fn run(&mut self) {
        while let Some(c) = self.peek() {
            // Most characters are text. They wait in `text` until the next tag.
            if c != '<' {
                self.text.push(c);
                self.pos += 1;
            // Check for a comment before the other `<!` forms, because "<!--" also starts with "<!".
            } else if self.starts_with("<!--") {
                self.comment();
            } else if self.starts_with("<!doctype") {
                self.doctype();
            } else if self.starts_with("<!") || self.starts_with("<?") {
                // For example `<![CDATA[...]]>` or `<?xml ...?>`. HTML keeps them as comments.
                self.bogus_comment();
            // An end tag needs a letter after "</". So "</ " and "</3" are not end tags.
            } else if self.peek_at(1) == Some('/') && self.peek_at(2).is_some_and(is_letter) {
                self.end_tag();
            // A start tag needs a letter after "<". So "<3" and "< b" are text.
            } else if self.peek_at(1).is_some_and(is_letter) {
                self.start_tag();
            } else {
                // A '<' that does not start a tag is text, for example "a < b".
                self.text.push('<');
                self.pos += 1;
            }
        }
        // The last text has no tag after it, so put it in a token now.
        self.flush_text();
        self.tokens.push(Token::Eof);
    }

    /// Returns the character at the current position, or `None` at the end of the input.
    fn peek(&self) -> Option<char> {
        self.peek_at(0)
    }

    /// Returns the character `offset` positions after the current position, or `None` past the end.
    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    /// Returns true at `end_tag` ("</script") and then whitespace, '/', '>', or the end of
    /// the input. So "</scripts>" in a script is text.
    ///
    /// The HTML specification calls this an "appropriate end tag". The check for the next character
    /// makes sure that the name is complete, and not the start of a longer name.
    fn at_end_tag(&self, end_tag: &str) -> bool {
        self.starts_with(end_tag)
            && self
                .chars
                .get(self.pos + end_tag.chars().count())
                .is_none_or(|&c| is_html_whitespace(c) || c == '/' || c == '>')
    }

    /// Returns true if the input at the current position starts with `s`. Ignores ASCII case.
    ///
    /// HTML is not case-sensitive for tag names and keywords, so `<!DOCTYPE` and `<!doctype` are equal.
    /// This method does not move the position.
    fn starts_with(&self, s: &str) -> bool {
        let mut i = self.pos;
        // Compare one character at a time. Stop at the first difference or at the end of the input.
        for expected in s.chars() {
            match self.chars.get(i) {
                Some(c) if c.eq_ignore_ascii_case(&expected) => i += 1,
                _ => return false,
            }
        }
        true
    }

    /// Returns the characters up to `end`, and moves past `end`.
    /// If `end` is not in the input, returns all the remaining characters.
    ///
    /// For example, at "abc-->x", `read_until("-->")` returns "abc" and stops before "x".
    fn read_until(&mut self, end: &str) -> String {
        let start = self.pos;
        // Move forward until `end` starts at the current position.
        while self.pos < self.chars.len() && !self.starts_with(end) {
            self.pos += 1;
        }
        let result: String = self.chars[start..self.pos].iter().collect();
        // Move past `end`. `min` stops the position at the end of the input when `end` is missing.
        self.pos = (self.pos + end.chars().count()).min(self.chars.len());
        result
    }

    /// Returns the characters while `keep` is true. Stops before the first character that fails.
    fn read_while(&mut self, keep: impl Fn(char) -> bool) -> String {
        let start = self.pos;
        while self.peek().is_some_and(&keep) {
            self.pos += 1;
        }
        self.chars[start..self.pos].iter().collect()
    }

    /// Moves past spaces, tabs, line feeds, form feeds, and carriage returns.
    fn skip_whitespace(&mut self) {
        self.read_while(is_html_whitespace);
    }

    /// Puts the waiting text characters into a `Text` token.
    ///
    /// The decoding of character references happens here, after the full text run is known. Then a
    /// reference is decoded one time, and a tag can never come from a reference: `&lt;p>` is text.
    fn flush_text(&mut self) {
        if !self.text.is_empty() {
            let text = decode_char_refs(&std::mem::take(&mut self.text));
            self.tokens.push(Token::Text(text));
        }
    }

    /// Adds `token` to the list. First it adds the waiting text, so the tokens stay in source order.
    fn emit(&mut self, token: Token) {
        self.flush_text();
        self.tokens.push(token);
    }

    /// `<!-- content -->`
    ///
    /// The content can contain `<` and `>`. Only `-->` ends the comment. With no `-->`, the comment
    /// takes the rest of the input.
    fn comment(&mut self) {
        self.pos += "<!--".len();
        let content = self.read_until("-->");
        self.emit(Token::Comment(content));
    }

    /// `<!doctype html>`
    ///
    /// The doctype tells the browser that the page uses modern HTML. Old pages without it get "quirks
    /// mode", where some layout rules copy bugs of old browsers.
    fn doctype(&mut self) {
        self.pos += "<!doctype".len();
        let content = self.read_until(">");
        self.emit(Token::Doctype(content.trim().to_ascii_lowercase()));
    }

    /// `<!...>` or `<?...>` that is not a comment or a doctype. It becomes a comment up to the next `>`.
    fn bogus_comment(&mut self) {
        // Move past "<!" or "<?". Both have two characters.
        self.pos += 2;
        let content = self.read_until(">");
        self.emit(Token::Comment(content));
    }

    /// `</name>`. Any text after the name is ignored.
    ///
    /// For example, `</p class=x>` gives `EndTag { name: "p" }`. End tags cannot have attributes.
    fn end_tag(&mut self) {
        self.pos += "</".len();
        // The name ends at whitespace, '/', or '>'.
        let name = self.read_while(|c| !is_html_whitespace(c) && c != '/' && c != '>');
        // Skip the rest of the tag up to and including '>'.
        self.read_until(">");
        self.emit(Token::EndTag {
            name: name.to_ascii_lowercase(),
        });
    }

    /// `<name attr="value" attr2=value attr3>` or `<name ... />`
    ///
    /// After a raw text start tag (`<script>`, `<style>`, `<title>`, `<textarea>`), this method also reads
    /// the content up to the end tag, and makes one `Text` token from it.
    fn start_tag(&mut self) {
        self.pos += "<".len();
        // The name ends at whitespace, '/', or '>'. Names are not case-sensitive: `<P>` is `<p>`.
        let name = self
            .read_while(|c| !is_html_whitespace(c) && c != '/' && c != '>')
            .to_ascii_lowercase();
        let mut attributes: Vec<(String, String)> = Vec::new();
        let mut self_closing = false;

        // Read attributes until '>' or the end of the input.
        loop {
            self.skip_whitespace();
            match self.peek() {
                // A tag with no '>' at the end of the input still gives a token.
                None => break,
                Some('>') => {
                    self.pos += 1;
                    break;
                }
                // A '/' is self-closing only when '>' follows it. A '/' in other places is ignored.
                Some('/') => {
                    self.pos += 1;
                    self_closing = self.peek() == Some('>');
                }
                Some(_) => {
                    let (attr_name, value) = self.attribute();
                    // If a name occurs two times, the first value is used.
                    if !attributes.iter().any(|(n, _)| *n == attr_name) {
                        attributes.push((attr_name, value));
                    }
                }
            }
        }

        // Find the content type of the element. `Some(false)`: raw text, references stay as text.
        // `Some(true)`: raw text, references are decoded. `None`: normal HTML content.
        let kind = if RAW_TEXT.contains(&name.as_str()) {
            Some(false)
        } else if ESCAPABLE_RAW_TEXT.contains(&name.as_str()) {
            Some(true)
        } else {
            None
        };

        self.emit(Token::StartTag {
            name: name.clone(),
            attributes,
            self_closing,
        });

        // For script, style, title, and textarea: all characters up to the end tag are text.
        if let (Some(decode), false) = (kind, self_closing) {
            let end_tag = format!("</{name}");
            let start = self.pos;
            // Only a full end tag stops the content. "</scripts>" or "</b>" in a script is text.
            // With no end tag, the content takes the rest of the input.
            while self.pos < self.chars.len() && !self.at_end_tag(&end_tag) {
                self.pos += 1;
            }
            let raw: String = self.chars[start..self.pos].iter().collect();
            if !raw.is_empty() {
                let text = if decode { decode_char_refs(&raw) } else { raw };
                self.tokens.push(Token::Text(text));
            }
            // The main loop reads the end tag.
        }
    }

    /// One attribute: `name`, `name=value`, `name="value"`, or `name='value'`.
    ///
    /// Returns the name in lowercase and the value with character references decoded. An attribute
    /// with no `=` has an empty value.
    fn attribute(&mut self) -> (String, String) {
        // The first character is always part of the name, so the loop always moves forward.
        let first = self.peek().unwrap_or_default();
        self.pos += 1;
        let rest = self.read_while(|c| !is_html_whitespace(c) && !matches!(c, '/' | '>' | '='));
        let name = format!("{first}{rest}").to_ascii_lowercase();

        // Whitespace is allowed around '='. With no '=', the attribute has no value.
        self.skip_whitespace();
        if self.peek() != Some('=') {
            return (name, String::new());
        }
        self.pos += 1;
        self.skip_whitespace();

        let raw = match self.peek() {
            // A quoted value ends at the same quote. It can contain spaces and '>'.
            Some(quote @ ('"' | '\'')) => {
                self.pos += 1;
                self.read_until(&quote.to_string())
            }
            // A value with no quotes ends at whitespace or '>'.
            _ => self.read_while(|c| !is_html_whitespace(c) && c != '>'),
        };
        // References in attribute values are decoded too: `href="?a=1&amp;b=2"` gives "?a=1&b=2".
        (name, decode_char_refs(&raw))
    }
}

/// HTML whitespace is only these five ASCII characters.
/// `char::is_whitespace` also accepts U+00A0 (`&nbsp;`), and that is not HTML whitespace.
///
/// The five characters are space, tab (U+0009), line feed (U+000A), form feed (U+000C), and carriage
/// return (U+000D). The tokenizer uses this function to find the end of a tag name or an attribute.
pub fn is_html_whitespace(c: char) -> bool {
    c.is_ascii_whitespace() // The same five characters.
}

/// Returns true for an ASCII letter. A tag name must start with one.
fn is_letter(c: char) -> bool {
    c.is_ascii_alphabetic()
}

/// Replaces character references with their characters.
///
/// - Named: `&amp;` gives `&`. HTML has more than 2000 names. We know a few common ones.
/// - Decimal: `&#169;` gives `©`.
/// - Hexadecimal: `&#xA9;` gives `©`.
///
/// A reference that we do not know stays as text.
///
/// This version needs the `;` at the end. Real browsers also accept some old names without it, for
/// example `&copy` in old pages.
pub fn decode_char_refs(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    // Copy the text before each '&', then try to decode a reference at the '&'.
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        match decode_one(rest) {
            Some((c, used)) => {
                out.push(c);
                rest = &rest[used..];
            }
            // Not a reference that we know: keep the '&' as text and continue after it.
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Decodes one reference at the start of `s`. Returns the character and the number of bytes used.
///
/// `s` starts with '&'. For example, `decode_one("&amp; x")` returns `Some(('&', 5))`. Returns `None`
/// if `s` does not start with a reference that we know.
fn decode_one(s: &str) -> Option<(char, usize)> {
    // A reference ends at ';'. With no ';' in the text, it is not a reference.
    let semi = s.find(';')?;
    if semi > 32 {
        return None; // Too long to be a reference.
    }
    // The text between '&' and ';', for example "amp" or "#x26".
    let body = &s[1..semi];
    // A numeric reference starts with '#'. "#x" or "#X" means hexadecimal digits.
    let c = if let Some(number) = body.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse::<u32>().ok()?,
        };
        // Code 0 and values that are not Unicode characters give the replacement character.
        char::from_u32(code)
            .filter(|&c| c != '\0')
            .unwrap_or('\u{FFFD}')
    } else {
        // A named reference. Each name maps to one Unicode character.
        match body {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            // A no-break space. Line breaking does not break the line at it.
            "nbsp" => '\u{A0}',
            "copy" => '©',
            "reg" => '®',
            "trade" => '™',
            "hellip" => '…',
            "mdash" => '—',
            "ndash" => '–',
            "laquo" => '«',
            "raquo" => '»',
            "lsquo" => '‘',
            "rsquo" => '’',
            "ldquo" => '“',
            "rdquo" => '”',
            "middot" => '·',
            "bull" => '•',
            _ => return None,
        }
    };
    // The bytes used include the ';'. All the reference characters are ASCII, so bytes equal characters.
    Some((c, semi + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Makes a start tag token with no `/>`.
    fn start(name: &str, attributes: &[(&str, &str)]) -> Token {
        Token::StartTag {
            name: name.to_string(),
            attributes: attributes
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_string()))
                .collect(),
            self_closing: false,
        }
    }

    /// Makes an end tag token.
    fn end(name: &str) -> Token {
        Token::EndTag {
            name: name.to_string(),
        }
    }

    /// Makes a text token.
    fn text(s: &str) -> Token {
        Token::Text(s.to_string())
    }

    // Tag names are not case-sensitive, so `<P>` and `</p>` give the same name.
    #[test]
    fn tags_and_text() {
        assert_eq!(
            tokenize("<P>Hi</p>"),
            vec![start("p", &[]), text("Hi"), end("p"), Token::Eof]
        );
    }

    // All four attribute forms work, and references in values are decoded.
    #[test]
    fn attribute_forms() {
        let tokens = tokenize(r#"<a HREF="/x?a=1&amp;b=2" id='main' class=big hidden>"#);
        assert_eq!(
            tokens[0],
            start(
                "a",
                &[
                    ("href", "/x?a=1&b=2"),
                    ("id", "main"),
                    ("class", "big"),
                    ("hidden", "")
                ]
            )
        );
    }

    // The HTML specification keeps the first value of a repeated attribute.
    #[test]
    fn first_duplicate_attribute_wins() {
        assert_eq!(tokenize("<p id=a id=b>")[0], start("p", &[("id", "a")]));
    }

    // `/>` sets the self-closing flag, for example in `<br/>`.
    #[test]
    fn self_closing() {
        assert_eq!(
            tokenize("<br/>")[0],
            Token::StartTag {
                name: "br".into(),
                attributes: vec![],
                self_closing: true
            }
        );
    }

    // The doctype is in lowercase, and the comment keeps its spaces.
    #[test]
    fn comment_and_doctype() {
        assert_eq!(
            tokenize("<!DOCTYPE html><!-- note -->x"),
            vec![
                Token::Doctype("html".into()),
                Token::Comment(" note ".into()),
                text("x"),
                Token::Eof
            ]
        );
    }

    // Error recovery: a '<' with no letter after it is text, not a tag.
    #[test]
    fn less_than_that_is_not_a_tag() {
        assert_eq!(tokenize("a < b <3"), vec![text("a < b <3"), Token::Eof]);
    }

    // Script content is raw: '<' does not start a tag, and "&amp;" stays as written.
    #[test]
    fn script_content_is_raw() {
        assert_eq!(
            tokenize("<script>if (a<b) x='&amp;'</script>"),
            vec![
                start("script", &[]),
                text("if (a<b) x='&amp;'"),
                end("script"),
                Token::Eof
            ]
        );
    }

    // "</scripts>" does not end a script, but "</script >" does. A wrong end would break the script.
    #[test]
    fn script_ends_only_at_a_full_end_tag() {
        assert_eq!(
            tokenize(r#"<script>s = "</scripts>"; a<b</script ><p>"#),
            vec![
                start("script", &[]),
                text(r#"s = "</scripts>"; a<b"#),
                end("script"),
                start("p", &[]),
                Token::Eof
            ]
        );
    }

    // Title content is escapable raw text: references are decoded, but tags stay as text.
    #[test]
    fn title_content_decodes_refs_but_has_no_tags() {
        assert_eq!(
            tokenize("<title>A &amp; <b>B</b></title>")[1],
            text("A & <b>B</b>")
        );
    }

    // Named, decimal, and hexadecimal references decode. Unknown names stay. Code 0 gives U+FFFD.
    #[test]
    fn char_refs() {
        assert_eq!(
            decode_char_refs("&lt;&#65;&#x42;&nbsp;&copy;"),
            "<AB\u{A0}©"
        );
        assert_eq!(
            decode_char_refs("a & b &unknown; &#0;"),
            "a & b &unknown; \u{FFFD}"
        );
    }
}
