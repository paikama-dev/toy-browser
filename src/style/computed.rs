//! Computed values: the final value of each property for one element.
//!
//! ```text
//! specified values          --compute-->  ComputedStyle
//! { "display": [block] }                  display: Block
//! ```
//!
//! The cascade gives "specified values": the CSS values that won, for example
//! `display: block`. Computing turns them into values that the browser can use directly:
//! here, one `Display` value for each element.
//!
//! In this step, the browser computes one property, `display`. It tells if an element starts
//! on a new line (`block`), flows in a line with text (`inline`), or is not shown (`none`).
//!
//! A real browser computes several hundred properties. It shares one computed style between
//! elements with the same style, to save memory.

use std::collections::HashMap;

use crate::css::Value;

/// How an element takes part in layout.
///
/// The `display` property sets it. The HTML tag does not: the user-agent stylesheet gives
/// `<div>` the value `block`, and the page can change that.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Display {
    /// Starts on a new line and uses the full width: `<div>`, `<p>`, `<h1>`.
    Block,
    /// Flows in a line with text: `<span>`, `<a>`, `<b>`.
    Inline,
    /// Not shown, and takes no space: `<head>`, `<script>`.
    None,
}

/// The computed value of each supported property, for one element or text node.
#[derive(Debug, Clone, PartialEq)]
pub struct ComputedStyle {
    /// How the element takes part in layout: as a block, in a line with text, or not at all.
    pub display: Display,
}

impl Default for ComputedStyle {
    /// The initial value of each property, from the CSS specifications.
    ///
    /// A property gets its initial value when no rule sets it.
    fn default() -> Self {
        ComputedStyle {
            // The initial value of `display` is `inline`. The user-agent stylesheet makes
            // `<div>`, `<p>`, and the other block elements `block`.
            display: Display::Inline,
        }
    }
}

/// Specified values after the cascade: property name to its values.
///
/// Example: `{"display": [Keyword("block")]}`.
pub type Specified = HashMap<String, Vec<Value>>;

/// Turns the specified values of an element into its computed style.
///
/// In this step, only `display` is computed. A `display` value that is not one keyword keeps
/// the initial value, `inline`.
pub fn compute(specified: &Specified) -> ComputedStyle {
    // Start from the initial values. Each specified value then replaces one property.
    let mut style = ComputedStyle::default();
    // `display` takes one keyword. Any other value keeps the initial value.
    if let Some([Value::Keyword(k)]) = specified.get("display").map(Vec::as_slice) {
        // Map each `display` keyword to the nearest layout that we support.
        // Flex and grid containers, tables, and table rows lay out as blocks.
        // An unknown keyword, for example `inline-block`, lays out as inline.
        style.display = match k.as_str() {
            "none" => Display::None,
            "block" | "list-item" | "flex" | "grid" | "table" | "table-row" | "flow-root" => {
                Display::Block
            }
            _ => Display::Inline,
        };
    }
    style
}
