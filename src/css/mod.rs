//! CSS parsing: CSS text in, `Stylesheet` out.
//!
//! ```text
//! "p.intro { color: red }"  --parser-->  Stylesheet { rules: [Rule { selectors, declarations }] }
//! ```
//!
//! CSS (Cascading Style Sheets) tells the browser how each element looks: its color, its font size, its
//! margins, and more. HTML gives the structure of the page. CSS gives the presentation.
//!
//! A page gets CSS from three places: `<style>` elements, `<link rel=stylesheet>` files, and the `style`
//! attribute of one element. This browser reads only the `<style>` elements. They contain full rules,
//! and `parse` reads them.
//!
//! The parser (`parser.rs`) reads the text. The data model (`stylesheet.rs`) holds the result. This stage
//! does not know about the DOM tree.
//!
//! In this step, the browser parses the CSS and prints it with `--dump-css`. It does not use the rules
//! to draw the page.
//!
//! A real browser first splits CSS into tokens with the algorithm of the CSS Syntax specification. Then it
//! parses each property value with the grammar of that property. This toy reads the characters directly,
//! and it knows only a small set of selectors and value types.

// The CSS parser: text in, `Stylesheet` out.
mod parser;
// The CSS data model: stylesheet, rule, selector, declaration, and value.
mod stylesheet;

// The public item of the CSS stage. `main.rs` uses it to parse the text of the `<style>` elements.
pub use parser::parse;
