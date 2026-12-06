//! Media queries: the `media` attribute of `<link>` and `<style>`, for example
//! `media="screen and (max-width: 600px)"`.
//!
//! ```text
//! media list + window width  --media_matches-->  true (use the stylesheet) or false
//! ```
//!
//! A media query lets one page have different styles for different devices. A "media type"
//! names a kind of device: `screen` for a display, `print` for paper. A "media feature" tests
//! one property of the device, for example its width: `(max-width: 600px)`.
//!
//! The page gets its style one time, when it loads. So a query uses the start width of the
//! window, and a resize does not change which stylesheets apply.
//!
//! A real browser also reads `@media` blocks inside a stylesheet. It tests the queries again
//! each time the window changes size, and then styles the page again. It supports many more
//! features, for example `prefers-color-scheme` and `resolution`. This toy reads only the
//! `media` attribute.

use super::computed::media_px;
use crate::css::{self, Value};

/// Returns true if the media query list `list` matches a screen `width` CSS pixels wide.
///
/// We support the media types `all` and `screen`, `not` and `only`, and the features
/// `min-width`, `max-width`, and `orientation`. A query with another feature does not match.
/// An empty list matches.
///
/// ```text
/// "print, screen"                       a comma means "or": screen matches
/// "only screen and (max-width: 480px)"  "and" joins parts: all parts must match
/// "not print"                           "not" inverts the full query: matches
/// ```
pub fn media_matches(list: &str, width: f32) -> bool {
    // Media types and feature names are not case-sensitive. A comma separates queries, and
    // the list matches if one query matches.
    list.to_ascii_lowercase().split(',').any(|query| {
        let query = query.trim();
        // `not` inverts the result of the full query. `only` has no effect: old browsers
        // did not know it, so it hid the query from them.
        let (negate, query) = match query.strip_prefix("not ") {
            Some(rest) => (true, rest),
            None => (false, query.strip_prefix("only ").unwrap_or(query)),
        };
        // An empty query matches all devices. Otherwise all parts must match. The `!=`
        // inverts the result when `negate` is true.
        query.is_empty() || query.split(" and ").all(|part| part_matches(part, width)) != negate
    })
}

/// One part of a query: a media type (`screen`), or a feature in parentheses
/// (`(max-width: 600px)`).
///
/// Returns true if the part matches a screen `width` CSS pixels wide. An unknown media type
/// or feature does not match.
fn part_matches(part: &str, width: f32) -> bool {
    let part = part.trim();
    // A part without parentheses is a media type. This browser draws on a screen, so only
    // `all` and `screen` match. `print` does not.
    let Some(feature) = part.strip_prefix('(').and_then(|p| p.strip_suffix(')')) else {
        return matches!(part, "all" | "screen");
    };
    // A feature has the form of a CSS declaration.
    let Some(decl) = css::parse_declarations(feature).into_iter().next() else {
        return false;
    };
    // A feature has exactly one value. A feature without a value, for example `(color)`,
    // does not match.
    let [value] = decl.values.as_slice() else {
        return false;
    };
    match decl.name.as_str() {
        // `min-width: 48em` matches a window that is 48em wide or wider.
        "min-width" => media_px(value).is_some_and(|v| width >= v),
        "max-width" => media_px(value).is_some_and(|v| width <= v),
        // Landscape means wider than tall. The window opens wider than tall, and the query
        // does not know the height, so `landscape` always matches.
        "orientation" => matches!(value, Value::Keyword(k) if k == "landscape"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Media types, `not`, `only`, width features, and an unknown feature give the correct
    // result. A wrong result loads a print or mobile stylesheet on a desktop screen.
    #[test]
    fn media_queries() {
        assert!(media_matches("", 1024.0));
        assert!(media_matches("screen", 1024.0));
        assert!(media_matches("print, screen", 1024.0));
        assert!(!media_matches("print", 1024.0));
        assert!(!media_matches("only screen and (max-width: 480px)", 1024.0));
        assert!(media_matches("only screen and (max-width: 480px)", 400.0));
        assert!(media_matches("screen and (min-width: 48em)", 1024.0));
        assert!(media_matches("screen and (orientation: landscape)", 1024.0));
        assert!(!media_matches("not screen", 1024.0));
        assert!(media_matches("not print", 1024.0));
        assert!(!media_matches("(prefers-color-scheme: dark)", 1024.0));
    }
}
