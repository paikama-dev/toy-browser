//! CSS parser: CSS text in, `Stylesheet` out.
//!
//! ```text
//! "h1, p.intro { color: red; margin: 0 8px }"
//!
//! Rule {
//!     selectors:    [h1, p.intro]
//!     declarations: [color: rgb(255 0 0), margin: 0 8px]
//! }
//! ```
//!
//! CSS syntax. A stylesheet is a list of rules. A rule (the specification says "qualified rule") has a
//! prelude and a block in braces. For a style rule, the prelude is a list of selectors, and the block is a
//! list of declarations. A declaration is a property name, a colon, and a value: `color: red`.
//!
//! The parser works in three levels:
//! 1. Rules. Read text up to `{` (the selector text), then up to the matching `}` (the declarations).
//! 2. Selectors. Parse `nav > a.active, h1` into `Selector` values.
//! 3. Declarations. Split on `;`, then on the first `:`, then parse each value.
//!
//! CSS has a forgiving error rule: when the parser finds an error, it skips
//! the smallest part that contains the error, and continues.
//! - A selector that is not valid (or that we do not support) drops the full rule.
//! - A declaration that is not valid drops only that declaration.
//!
//! This rule lets new CSS features work in old browsers. An old browser skips a new property or a new
//! selector, and it still uses all the other rules of the page.
//!
//! Comments. `/* ... */` can occur anywhere outside a string. The parser removes them before it reads the
//! rules.
//!
//! At-rules. A rule that starts with `@` is an at-rule, for example `@media`, `@import`, or `@font-face`.
//! An at-rule ends at `;` or after its `{ }` block.
//!
//! Values. The parser changes each value into a typed `Value`: a keyword, a length with a unit, a
//! percentage, a number, a color, or a string. A value that it does not know stays as text in
//! `Value::Other`.
//!
//! Colors. A color can be a name (`red`), a hex code (`#f80`, `#ff8800`), or an `rgb()` function.
//!
//! We do not support pseudo-classes (`:hover`), attribute selectors (`[type=text]`),
//! or the `+` and `~` combinators. Rules with them are dropped. We also skip
//! at-rules, for example `@media` and `@import`, with all their content.
//!
//! A real browser uses a tokenizer from the CSS Syntax specification, then a separate grammar for each
//! property. It also knows escapes (`\31 0`), nested rules, and many more selectors and value types.

use super::stylesheet::{
    Color, Combinator, Compound, Declaration, Rule, Selector, Stylesheet, Unit, Value,
};

/// Parses CSS source text.
///
/// This function never fails. Text that is not valid CSS gives fewer rules, not an error.
pub fn parse(source: &str) -> Stylesheet {
    // Remove comments first. Then the other steps do not need to know about them.
    let source = strip_comments(source);
    let mut cursor = Cursor::new(&source);
    let mut rules = Vec::new();

    // Each loop step reads one rule, one at-rule, or one piece of text to skip.
    loop {
        cursor.skip_whitespace();
        if cursor.at_end() {
            break;
        }
        // Old pages put "<!--" and "-->" around CSS, to hide it from very old browsers.
        if cursor.eat("<!--") || cursor.eat("-->") {
            continue;
        }
        match cursor.peek() {
            Some('@') => {
                // "@import url(a.css);" ends at ';'. "@media screen { ... }" ends after its block.
                let (_, stop) = cursor.read_until(&[';', '{']);
                if stop == Some('{') {
                    cursor.read_block();
                }
            }
            Some('}') => cursor.pos += 1, // A '}' with no '{' is an error. Skip it.
            _ => {
                // A style rule: the prelude (selector text), then the block (declarations).
                let (prelude, stop) = cursor.read_until(&['{']);
                if stop.is_none() {
                    break; // No block: the end of the input.
                }
                let block = cursor.read_block();
                // A selector list that is not valid drops the full rule, also its declarations.
                if let Some(selectors) = parse_selector_list(&prelude) {
                    rules.push(Rule {
                        selectors,
                        declarations: parse_declarations(&block),
                    });
                }
            }
        }
    }
    Stylesheet { rules }
}

/// Removes `/* comments */`. Text in strings stays.
///
/// For example, `a { content: "/* x */" } /* note */` gives `a { content: "/* x */" }  `. A comment
/// with no `*/` takes the rest of the input.
fn strip_comments(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    // The open quote character when the loop is in a string, or `None` outside a string.
    let mut quote = None;
    while let Some(c) = chars.next() {
        match quote {
            // In a string: copy all characters. A backslash escapes the next character, also a quote.
            Some(q) => {
                out.push(c);
                if c == '\\' {
                    out.extend(chars.next());
                } else if c == q {
                    quote = None;
                }
            }
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                out.push(c);
            }
            // "/*" starts a comment. Skip characters up to and including "*/".
            None if c == '/' && chars.peek() == Some(&'*') => {
                chars.next();
                // `prev` starts as a space, so "/*/" does not end the comment.
                let mut prev = ' ';
                for c in chars.by_ref() {
                    if prev == '*' && c == '/' {
                        break;
                    }
                    prev = c;
                }
                out.push(' '); // A comment separates tokens, like whitespace.
            }
            None => out.push(c),
        }
    }
    out
}

/// A position in a list of characters, with helpers to read CSS.
struct Cursor {
    /// All the input characters. A `Vec<char>` allows look-ahead by character index.
    chars: Vec<char>,
    /// The index in `chars` of the next character to read.
    pos: usize,
}

impl Cursor {
    /// Makes a cursor at the start of `s`.
    fn new(s: &str) -> Cursor {
        Cursor {
            chars: s.chars().collect(),
            pos: 0,
        }
    }

    /// Returns true if no characters remain.
    fn at_end(&self) -> bool {
        self.pos >= self.chars.len()
    }

    /// Returns the character at the current position, or `None` at the end.
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    /// Returns the character `offset` positions after the current position, or `None` past the end.
    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    /// If the input at the current position starts with `s`, moves past it and returns true.
    ///
    /// The comparison is case-sensitive. If the input does not start with `s`, the position does not change.
    fn eat(&mut self, s: &str) -> bool {
        let n = s.chars().count();
        let matches = self.chars.len() >= self.pos + n
            && self.chars[self.pos..self.pos + n]
                .iter()
                .copied()
                .eq(s.chars());
        if matches {
            self.pos += n;
        }
        matches
    }

    /// Moves past whitespace characters.
    fn skip_whitespace(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    /// Returns the characters while `keep` is true. Stops before the first character that fails.
    fn read_while(&mut self, keep: impl Fn(char) -> bool) -> String {
        let start = self.pos;
        while self.peek().is_some_and(&keep) {
            self.pos += 1;
        }
        self.chars[start..self.pos].iter().collect()
    }

    /// Reads a quoted string at the current position. Returns the content without quotes.
    ///
    /// The current character is the open quote. A backslash keeps the next character, so `"a\"b"` gives
    /// `a"b`. A string with no close quote ends at the end of the input.
    fn read_string(&mut self) -> String {
        let quote = self.peek().unwrap_or('"');
        self.pos += 1;
        let mut out = String::new();
        while let Some(c) = self.peek() {
            self.pos += 1;
            match c {
                '\\' => {
                    out.extend(self.peek());
                    self.pos += 1;
                }
                c if c == quote => break,
                c => out.push(c),
            }
        }
        out
    }

    /// Copies a quoted string, with its quotes, to `out`.
    ///
    /// The scanners `read_until` and `read_block` use it, so a `;`, `{`, or `}` in a string does not
    /// end a rule or a declaration.
    fn copy_string(&mut self, out: &mut String) {
        let quote = self.peek().unwrap_or('"');
        let start = self.pos;
        self.pos += 1;
        // Find the close quote. A backslash skips the next character.
        while let Some(c) = self.peek() {
            self.pos += 1;
            if c == '\\' {
                self.pos += 1;
            } else if c == quote {
                break;
            }
        }
        // A backslash at the end of the input can move `pos` past the end. `min` keeps the slice valid.
        let end = self.pos.min(self.chars.len());
        out.extend(&self.chars[start..end]);
    }

    /// Reads up to a character in `stops`, and moves past it.
    /// A stop character in a string or in parentheses does not count.
    /// Returns the text and the stop character (`None` at the end of the input).
    ///
    /// For example, at `url(a;b.png); x`, with `stops = [';']`, it returns `("url(a;b.png)", Some(';'))`.
    fn read_until(&mut self, stops: &[char]) -> (String, Option<char>) {
        let mut out = String::new();
        // The parenthesis depth. It can go below zero when the text has an extra ')'.
        let mut depth = 0;
        while let Some(c) = self.peek() {
            match c {
                '"' | '\'' => {
                    self.copy_string(&mut out);
                    continue;
                }
                // Check for a stop first, so that ')' can be a stop character.
                c if depth <= 0 && stops.contains(&c) => {
                    self.pos += 1;
                    return (out, Some(c));
                }
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            out.push(c);
            self.pos += 1;
        }
        (out, None)
    }

    /// Reads up to the `}` that matches an `{` that we read before. Nested blocks are included.
    ///
    /// Returns the text between the braces, without the last `}`. The cursor moves past that `}`. With no
    /// matching `}`, the block takes the rest of the input, as the CSS specification says.
    fn read_block(&mut self) -> String {
        let mut out = String::new();
        // The open `{` is already read, so the depth starts at 1.
        let mut depth = 1;
        while let Some(c) = self.peek() {
            match c {
                '"' | '\'' => {
                    self.copy_string(&mut out);
                    continue;
                }
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        self.pos += 1;
                        break;
                    }
                }
                _ => {}
            }
            out.push(c);
            self.pos += 1;
        }
        out
    }
}

// ---------- Selectors ----------

/// Parses `a, b.c, d > e`. Returns `None` if one selector is not valid:
/// then the full rule is dropped.
///
/// A comma separates the selectors of a selector list. The rule applies to an element that matches one or
/// more of them.
fn parse_selector_list(text: &str) -> Option<Vec<Selector>> {
    let mut cursor = Cursor::new(text);
    let mut selectors = Vec::new();
    loop {
        let (part, stop) = cursor.read_until(&[',']);
        // `?` returns `None` for the full list when one selector is not valid.
        selectors.push(parse_selector(&part)?);
        if stop.is_none() {
            return Some(selectors);
        }
    }
}

/// Parses one selector, for example `nav > ul a.active`.
///
/// A selector is a list of compound selectors with a combinator between each pair. Whitespace is the
/// descendant combinator. `>` is the child combinator. Returns `None` if the selector is empty, has a
/// combinator at the start or the end, or contains a part that we do not support.
fn parse_selector(text: &str) -> Option<Selector> {
    let mut cursor = Cursor::new(text);
    let mut compounds = Vec::new();
    let mut combinators = Vec::new();
    // A `>` that waits for the compound on its right side.
    let mut pending: Option<Combinator> = None;

    loop {
        cursor.skip_whitespace();
        match cursor.peek() {
            None => break,
            Some('>') => {
                if compounds.is_empty() || pending.is_some() {
                    return None; // ">" with nothing on its left side.
                }
                pending = Some(Combinator::Child);
                cursor.pos += 1;
            }
            Some(_) => {
                let compound = parse_compound(&mut cursor)?;
                if !compounds.is_empty() {
                    // Only whitespace between two compounds: the descendant combinator.
                    combinators.push(pending.take().unwrap_or(Combinator::Descendant));
                }
                compounds.push(compound);
            }
        }
    }

    // An empty selector, or a `>` with nothing on its right side, is not valid.
    if compounds.is_empty() || pending.is_some() {
        return None;
    }
    Some(Selector {
        compounds,
        combinators,
    })
}

/// Parses one compound selector, for example `p.intro#first` or `*`.
///
/// A compound selector is a list of simple selectors with no space between them: an optional tag name
/// or `*`, then ids (`#x`) and classes (`.x`). The element must match all of them. Returns `None` for a
/// part that we do not support, or for an empty compound.
fn parse_compound(cursor: &mut Cursor) -> Option<Compound> {
    let mut compound = Compound::default();
    // True when the compound has at least one simple selector.
    let mut found = false;

    // The type selector comes first. `*` (the universal selector) matches all elements.
    if cursor.peek() == Some('*') {
        cursor.pos += 1;
        found = true;
    } else if cursor.peek().is_some_and(is_ident_start) {
        // Tag names are not case-sensitive in HTML, so `H1` is `h1`.
        compound.tag = Some(cursor.read_while(is_ident_char).to_ascii_lowercase());
        found = true;
    }

    // Then any number of ids and classes, until whitespace, '>', or the end.
    loop {
        match cursor.peek() {
            Some('#') => {
                cursor.pos += 1;
                compound.id = Some(read_ident(cursor)?);
            }
            Some('.') => {
                cursor.pos += 1;
                // Class names and ids are case-sensitive, so we keep the case.
                compound.classes.push(read_ident(cursor)?);
            }
            None | Some(' ' | '\t' | '\n' | '\r' | '>') => break,
            // ':', '[', '+', '~', '\\', or other characters that we do not support.
            Some(_) => return None,
        }
        found = true;
    }

    found.then_some(compound)
}

/// Reads an identifier, for example the name after `#` or `.`. Returns `None` if it is empty.
fn read_ident(cursor: &mut Cursor) -> Option<String> {
    let ident = cursor.read_while(is_ident_char);
    (!ident.is_empty()).then_some(ident)
}

/// Returns true for a character that can start an identifier: a letter, `_`, `-`, or a non-ASCII character.
///
/// The CSS specification allows `-` at the start, for example `-webkit-box`. It also allows escapes,
/// which this toy does not support.
fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c == '-' || !c.is_ascii()
}

/// Returns true for a character that can be in an identifier after the first character.
fn is_ident_char(c: char) -> bool {
    is_ident_start(c) || c.is_ascii_digit()
}

// ---------- Declarations ----------

/// Parses `color: red; margin: 0 8px !important`.
/// The `style` attribute of an element uses this form too.
///
/// Returns the valid declarations in source order. A declaration that is not valid is dropped, and
/// the parser continues after the next `;`.
pub fn parse_declarations(block: &str) -> Vec<Declaration> {
    let mut cursor = Cursor::new(block);
    let mut declarations = Vec::new();
    loop {
        // `read_until` ignores a ';' in a string or in parentheses, for example in `url(a;b)`.
        let (text, stop) = cursor.read_until(&[';']);
        if let Some(d) = parse_declaration(&text) {
            declarations.push(d);
        }
        if stop.is_none() {
            return declarations;
        }
    }
}

/// Parses one declaration, for example `margin: 0 8px !important`.
///
/// Returns `None` if there is no `:`, the name is empty or is not an identifier, the value contains
/// `{`, or the value is empty.
fn parse_declaration(text: &str) -> Option<Declaration> {
    // The name is the text before the first ':'. The value can contain more ':' characters.
    let (name, value) = text.split_once(':')?;
    // Property names are not case-sensitive: `COLOR` is `color`.
    let name = name.trim().to_ascii_lowercase();
    if name.is_empty() || !name.chars().all(is_ident_char) || value.contains('{') {
        return None;
    }

    // `!important` at the end of the value makes the declaration win over normal declarations in the
    // cascade. It is not part of the value.
    let mut value = value.trim();
    let mut important = false;
    if let Some(i) = value.rfind('!')
        && value[i + 1..].trim().eq_ignore_ascii_case("important")
    {
        important = true;
        value = value[..i].trim_end();
    }

    // A declaration with no value, for example `width:`, is not valid.
    let values = parse_values(value);
    if values.is_empty() {
        return None;
    }
    Some(Declaration {
        name,
        values,
        important,
    })
}

// ---------- Values ----------

/// Parses a value, for example `0 8px`, `#333`, `"Helvetica Neue", Arial`, or `rgb(0 0 0 / 50%)`.
///
/// Whitespace separates the parts of a value. Commas and slashes are parts too, as `Value::Other`. The
/// parser does not check that the values fit the property. The style stage does that.
fn parse_values(text: &str) -> Vec<Value> {
    let mut cursor = Cursor::new(text);
    let mut values = Vec::new();
    loop {
        cursor.skip_whitespace();
        let Some(c) = cursor.peek() else {
            return values;
        };
        // The first character tells the type of the value.
        let value = if c == '"' || c == '\'' {
            Value::Str(cursor.read_string())
        } else if c == ',' || c == '/' {
            // A separator, for example in a font list or in `font: 12px/1.5 serif`.
            cursor.pos += 1;
            Value::Other(c.to_string())
        } else if c == '#' {
            // A hex color. If the digits are not valid, keep the text.
            cursor.pos += 1;
            let hex = cursor.read_while(is_ident_char);
            parse_hex_color(&hex).map_or_else(|| Value::Other(format!("#{hex}")), Value::Color)
        } else if starts_number(&cursor) {
            parse_dimension(&mut cursor)
        } else if is_ident_start(c) {
            let ident = cursor.read_while(is_ident_char);
            // An identifier with '(' after it is a function, for example `rgb(...)` or `url(...)`.
            if cursor.peek() == Some('(') {
                cursor.pos += 1;
                let (args, _) = cursor.read_until(&[')']);
                parse_function(&ident, &args)
            } else {
                // Keywords are not case-sensitive. A keyword can also be a color name.
                let keyword = ident.to_ascii_lowercase();
                named_color(&keyword).map_or(Value::Keyword(keyword), Value::Color)
            }
        } else {
            // Any other text up to the next whitespace. `c` is not whitespace, so the cursor moves forward.
            Value::Other(cursor.read_while(|c| !c.is_whitespace()))
        };
        values.push(value);
    }
}

/// Returns true if a number starts here: "5", ".5", "-5", "+.5".
///
/// A sign alone is not a number. So `-webkit-box` is an identifier, not a negative number.
fn starts_number(cursor: &Cursor) -> bool {
    let digit_or_dot = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit() || c == '.');
    match cursor.peek() {
        Some('+' | '-') => digit_or_dot(cursor.peek_at(1)),
        c => digit_or_dot(c),
    }
}

/// Parses a number and its unit: `12px`, `1.5em`, `50%`, `2`.
///
/// Lengths and units. A length is a number with a unit. `px` is a CSS pixel, 1/96 of an inch. `pt` is a
/// point, 1/72 of an inch, so 12pt is 16px. `em` is a multiple of the font size of the element. `rem` is a
/// multiple of the font size of the root element (`<html>`). A unit that we do not know gives
/// `Value::Other`.
fn parse_dimension(cursor: &mut Cursor) -> Value {
    let start = cursor.pos;
    // An optional sign, then digits and dots.
    if matches!(cursor.peek(), Some('+' | '-')) {
        cursor.pos += 1;
    }
    cursor.read_while(|c| c.is_ascii_digit() || c == '.');
    let number_text: String = cursor.chars[start..cursor.pos].iter().collect();
    // Text such as "1.2.3" is not a number. Keep it as text.
    let Ok(n) = number_text.parse::<f32>() else {
        return Value::Other(number_text);
    };

    // A percentage is relative to another value. The property decides which, for example the
    // width of the parent for `width: 50%`.
    if cursor.peek() == Some('%') {
        cursor.pos += 1;
        return Value::Percentage(n);
    }
    // Units are not case-sensitive: `PX` is `px`.
    let unit = cursor.read_while(is_ident_char).to_ascii_lowercase();
    match unit.as_str() {
        // No unit: a plain number, for example `line-height: 1.5` or `font-weight: 700`.
        "" => Value::Number(n),
        "px" => Value::Length(n, Unit::Px),
        "em" => Value::Length(n, Unit::Em),
        "rem" => Value::Length(n, Unit::Rem),
        "pt" => Value::Length(n, Unit::Pt),
        _ => Value::Other(format!("{number_text}{unit}")),
    }
}

/// Parses a function value, for example `rgb(255 0 0)`. `args` is the text in the parentheses.
///
/// Only `rgb()` and `rgba()` give a typed value. Other functions, for example `url()` and `calc()`,
/// stay as text in `Value::Other`.
fn parse_function(name: &str, args: &str) -> Value {
    // Function names are not case-sensitive.
    let lower = name.to_ascii_lowercase();
    if (lower == "rgb" || lower == "rgba")
        && let Some(color) = parse_rgb(args)
    {
        return Value::Color(color);
    }
    Value::Other(format!("{name}({args})"))
}

/// `#rgb`, `#rgba`, `#rrggbb`, or `#rrggbbaa`.
///
/// `hex` is the text after `#`. Each channel is a hexadecimal number from 00 to ff (0 to 255). Returns
/// `None` if `hex` has a character that is not a hex digit, or a length other than 3, 4, 6, or 8.
fn parse_hex_color(hex: &str) -> Option<Color> {
    // All characters must be ASCII hex digits. Then the byte slices below are always on character edges.
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    // One digit at index `i`, and two digits at `i` and `i + 1`.
    let digit = |i: usize| u8::from_str_radix(&hex[i..=i], 16).ok();
    let pair = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    match hex.len() {
        // In the short form each digit is doubled: #f80 is #ff8800.
        // Doubling a hex digit is the same as multiplying by 17 (0x11): 0xf * 17 = 0xff.
        3 | 4 => Some(Color {
            r: digit(0)? * 17,
            g: digit(1)? * 17,
            b: digit(2)? * 17,
            a: if hex.len() == 4 { digit(3)? * 17 } else { 255 },
        }),
        6 | 8 => Some(Color {
            r: pair(0)?,
            g: pair(2)?,
            b: pair(4)?,
            a: if hex.len() == 8 { pair(6)? } else { 255 },
        }),
        _ => None,
    }
}

/// `rgb(255, 0, 0)`, `rgba(255, 0, 0, 0.5)`, or `rgb(255 0 0 / 50%)`.
///
/// `args` is the text in the parentheses. The old syntax uses commas. The new syntax uses spaces and a
/// `/` before the alpha. This parser accepts both, and also a mix. Returns `None` if there are not three
/// or four parts, or if a part is not a number.
fn parse_rgb(args: &str) -> Option<Color> {
    // Split on commas, slashes, and whitespace, and drop the empty parts.
    let parts: Vec<&str> = args
        .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    // A channel is 0-255, or a percentage of 255.
    // 100% * 2.55 = 255. Values out of range are clamped, as the CSS specification says.
    let channel = |s: &str| -> Option<u8> {
        let v = match s.strip_suffix('%') {
            Some(p) => p.parse::<f32>().ok()? * 2.55,
            None => s.parse::<f32>().ok()?,
        };
        Some(v.round().clamp(0.0, 255.0) as u8)
    };
    // Alpha is 0-1, or a percentage.
    // The result is scaled to 0-255 for the `a` field: 0.5 gives 128.
    let alpha = |s: &str| -> Option<u8> {
        let v = match s.strip_suffix('%') {
            Some(p) => p.parse::<f32>().ok()? / 100.0,
            None => s.parse::<f32>().ok()?,
        };
        Some((v.clamp(0.0, 1.0) * 255.0).round() as u8)
    };
    // With no fourth part, the color is opaque (alpha 255).
    Some(Color {
        r: channel(parts[0])?,
        g: channel(parts[1])?,
        b: channel(parts[2])?,
        a: parts.get(3).map_or(Some(255), |s| alpha(s))?,
    })
}

/// Some of the 148 named CSS colors.
///
/// `name` must be in lowercase. Returns `None` for a name that is not in the list. `transparent` is a
/// color with alpha 0: it does not show.
fn named_color(name: &str) -> Option<Color> {
    let (r, g, b, a) = match name {
        "transparent" => (0, 0, 0, 0),
        "black" => (0, 0, 0, 255),
        "white" => (255, 255, 255, 255),
        "gray" | "grey" => (128, 128, 128, 255),
        "silver" => (192, 192, 192, 255),
        "red" => (255, 0, 0, 255),
        "maroon" => (128, 0, 0, 255),
        "orange" => (255, 165, 0, 255),
        "yellow" => (255, 255, 0, 255),
        "olive" => (128, 128, 0, 255),
        "lime" => (0, 255, 0, 255),
        "green" => (0, 128, 0, 255),
        "aqua" | "cyan" => (0, 255, 255, 255),
        "teal" => (0, 128, 128, 255),
        "blue" => (0, 0, 255, 255),
        "navy" => (0, 0, 128, 255),
        "fuchsia" | "magenta" => (255, 0, 255, 255),
        "purple" => (128, 0, 128, 255),
        _ => return None,
    };
    Some(Color { r, g, b, a })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Makes a color value from its four channels.
    fn rgb(r: u8, g: u8, b: u8, a: u8) -> Value {
        Value::Color(Color { r, g, b, a })
    }

    /// Parses `css` and prints it again. This shows the parser result in a short form.
    fn round_trip(css: &str) -> String {
        parse(css).to_string()
    }

    // Tag and property names change to lowercase, but class names keep their case.
    #[test]
    fn rule_with_selectors_and_declarations() {
        assert_eq!(
            round_trip("H1.Title , nav > ul a { COLOR: Red; margin: 0 8px !important }"),
            "h1.Title,  /* specificity (0,1,1) */\n\
             nav > ul a {  /* specificity (0,0,3) */\n  \
               color: rgb(255 0 0);\n  \
               margin: 0 8px !important;\n\
             }\n"
        );
    }

    // Specificity counts ids, classes, and tags. One id wins over any number of classes.
    #[test]
    fn specificity() {
        let s = |text: &str| parse_selector(text).unwrap().specificity();
        assert_eq!(s("*"), (0, 0, 0));
        assert_eq!(s("p"), (0, 0, 1));
        assert_eq!(s("div p.a.b"), (0, 2, 2));
        assert_eq!(s("#main .x"), (1, 1, 0));
        assert!(s("#a") > s(".a.b.c.d.e.f.g.h.i.j.k"));
    }

    // Selectors that are not valid or not supported give `None`, so their rule is dropped.
    #[test]
    fn selector_errors() {
        for bad in [
            "", "a >", "> a", "a > > b", "a:hover", "a[href]", "a + b", "a ~ b", "#", ".",
        ] {
            assert!(parse_selector(bad).is_none(), "{bad:?}");
        }
    }

    // Error recovery: a bad selector drops its own rule, and the next rule still parses.
    #[test]
    fn bad_selector_drops_whole_rule_only() {
        let sheet = parse("p, a:hover { color: red } div { color: blue }");
        assert_eq!(sheet.rules.len(), 1);
        assert_eq!(sheet.rules[0].selectors[0].to_string(), "div");
    }

    // Error recovery: a bad declaration drops only itself, and the good declarations stay.
    #[test]
    fn bad_declaration_drops_only_itself() {
        let sheet = parse("p { color red; : x; margin: 4px; ; width: }");
        let names: Vec<_> = sheet.rules[0]
            .declarations
            .iter()
            .map(|d| d.name.as_str())
            .collect();
        assert_eq!(names, vec!["margin"]);
    }

    // Comments, at-rules, and HTML comment markers are skipped. Braces and "/*" in strings do not count.
    #[test]
    fn comments_at_rules_and_strings() {
        let css = r#"
            /* comment with { brace */
            @import url("a;b.css");
            @media (max-width: 600px) { p { color: red } }
            <!-- a { content: "x } /* not a comment */"; color: blue } -->
        "#;
        let sheet = parse(css);
        assert_eq!(sheet.rules.len(), 1);
        let d = &sheet.rules[0].declarations;
        assert_eq!(
            d[0].values,
            vec![Value::Str("x } /* not a comment */".into())]
        );
        assert_eq!(d[1].values, vec![rgb(0, 0, 255, 255)]);
    }

    // Numbers, units, strings, keywords, and functions get the correct `Value` type.
    #[test]
    fn values() {
        assert_eq!(
            parse_values("-1.5em 50% 2 .5rem 12pt 3vh"),
            vec![
                Value::Length(-1.5, Unit::Em),
                Value::Percentage(50.0),
                Value::Number(2.0),
                Value::Length(0.5, Unit::Rem),
                Value::Length(12.0, Unit::Pt),
                Value::Other("3vh".into()),
            ]
        );
        assert_eq!(
            parse_values("\"Helvetica Neue\", Arial, sans-serif"),
            vec![
                Value::Str("Helvetica Neue".into()),
                Value::Other(",".into()),
                Value::Keyword("arial".into()),
                Value::Other(",".into()),
                Value::Keyword("sans-serif".into()),
            ]
        );
        assert_eq!(
            parse_values("url(a.png) no-repeat"),
            vec![
                Value::Other("url(a.png)".into()),
                Value::Keyword("no-repeat".into())
            ]
        );
    }

    // Hex, rgb(), rgba(), and named colors decode. A hex code with 5 digits is not a color.
    #[test]
    fn colors() {
        assert_eq!(parse_values("#f80"), vec![rgb(255, 136, 0, 255)]);
        assert_eq!(parse_values("#FF880080"), vec![rgb(255, 136, 0, 128)]);
        assert_eq!(parse_values("rgb(1, 2, 3)"), vec![rgb(1, 2, 3, 255)]);
        assert_eq!(parse_values("rgba(1,2,3,.5)"), vec![rgb(1, 2, 3, 128)]);
        assert_eq!(
            parse_values("rgb(100% 0% 0% / 25%)"),
            vec![rgb(255, 0, 0, 64)]
        );
        assert_eq!(parse_values("transparent"), vec![rgb(0, 0, 0, 0)]);
        assert_eq!(parse_values("#12345"), vec![Value::Other("#12345".into())]);
    }
}
