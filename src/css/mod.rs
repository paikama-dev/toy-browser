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
//! attribute of one element. This browser reads the `<style>` elements with `parse`, because they contain
//! full rules. A `style` attribute contains only declarations, so it uses `parse_declarations`.
//!
//! The parser (`parser.rs`) reads the text. The data model (`stylesheet.rs`) holds the result. This stage
//! does not know about the DOM tree.
//!
//! The style stage (`style/`) matches the rules of the stylesheet to the elements of the DOM tree.
//!
//! A real browser first splits CSS into tokens with the algorithm of the CSS Syntax specification. Then it
//! parses each property value with the grammar of that property. This toy reads the characters directly,
//! and it knows only a small set of selectors and value types.

// The CSS parser: text in, `Stylesheet` out.
mod parser;
// The CSS data model: stylesheet, rule, selector, declaration, and value.
mod stylesheet;

// The public items of the CSS stage. The style stage uses them to match rules and read values.
pub use parser::{parse, parse_declarations};
pub use stylesheet::{
    Color, Combinator, Compound, Declaration, Selector, Specificity, Stylesheet, Unit, Value,
};
