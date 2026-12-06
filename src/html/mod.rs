//! HTML parsing, first stage: text in, tokens out.
//!
//! ```text
//! "<p>Hi</p>"  --tokenizer-->  [StartTag p, Text "Hi", EndTag p]
//! ```
//!
//! The tokenizer (`tokenizer.rs`) solves the problem of the syntax. It reads characters and finds the
//! tags, the attributes, the text, and the comments. It knows nothing about which element contains which.
//!
//! The HTML specification defines the tokenizer as a separate algorithm. A real browser tokenizes while
//! the bytes arrive from the network. This toy tokenizes the full text in one call.

// The tokenizer: characters in, tokens out.
mod tokenizer;

// In this step, `main.rs` reads the tokens directly.
pub use tokenizer::{Token, tokenize};
