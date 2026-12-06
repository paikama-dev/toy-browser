//! HTML parsing: text in, DOM tree out.
//!
//! ```text
//! "<p>Hi</p>"  --tokenizer-->  [StartTag p, Text "Hi", EndTag p]  --tree builder-->  DOM tree
//! ```
//!
//! HTML parsing has two stages. Each stage solves one problem.
//!
//! The tokenizer (`tokenizer.rs`) solves the problem of the syntax. It reads characters and finds the
//! tags, the attributes, the text, and the comments. It knows nothing about which element contains which.
//!
//! The tree builder (`parser.rs`) solves the problem of the structure. It reads the tokens and decides
//! where each element goes in the tree. It adds missing tags and closes tags that the author did not close.
//!
//! The two stages are separate because each one is simpler alone. The HTML specification defines them as
//! two separate algorithms too. In a real browser the tree builder can also send instructions back to the
//! tokenizer, for example "the content of this element is raw text". This toy makes that decision in the
//! tokenizer.
//!
//! The DOM (`dom.rs`) is the output: a tree of nodes. Later stages (style, layout, paint) read only the
//! DOM. They never see the HTML text.
//!
//! A real browser parses while the bytes arrive from the network, and it can show a part of the page
//! before the download ends. It also runs scripts during parsing, and a script can change the DOM. This
//! toy parses the full text in one call and does not run scripts.

// The tree data types: `Node`, `NodeKind`, and `Element`.
mod dom;
// The tree builder: tokens in, DOM tree out.
mod parser;
// The tokenizer: characters in, tokens out.
mod tokenizer;

// The public items of the HTML stage. Other modules do not see the tokens.
pub use dom::{Element, Node, NodeKind, collapse_whitespace};
pub use parser::parse;
pub use tokenizer::is_html_whitespace;
