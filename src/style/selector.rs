//! Selector matching: does a selector apply to an element?
//!
//! ```text
//! selector + element + its ancestors  --matches-->  true or false
//! ```
//!
//! A selector is the part of a CSS rule before the `{`. It is a list of "compounds" joined by
//! "combinators". A compound is a set of conditions on one element, for example `ul.menu`. A
//! combinator says how two elements relate: a space means "inside", `>` means "direct child".
//!
//! Browsers match a selector from right to left. For `nav ul a`:
//! 1. Is the element an `<a>`? Most elements are not, so most checks stop here.
//! 2. Is one of its ancestors a `<ul>`?
//! 3. Is an ancestor of that `<ul>` a `<nav>`?
//!
//! Matching from left to right would start with every `<nav>` and search down,
//! which does much more work.
//!
//! A real browser also puts the rules in hash tables by their rightmost id, class, and tag.
//! Then it tests only the rules that can match an element. It also supports attribute
//! selectors (`[type=text]`), sibling combinators (`+`, `~`), and pseudo-classes (`:hover`).
//! This toy tests each rule against each element.

use crate::css::{Combinator, Compound, Selector};
use crate::html::Element;

/// Returns true if `selector` matches `element`.
/// `ancestors` lists the ancestor elements, from the root (`<html>`) to the parent.
pub fn matches(selector: &Selector, element: &Element, ancestors: &[&Element]) -> bool {
    // The rightmost compound must match the element itself. Only then look at the ancestors.
    let last = selector.compounds.len() - 1;
    matches_compound(&selector.compounds[last], element) && matches_left(selector, last, ancestors)
}

/// The compound at index `i` matched. Checks the compounds on its left side,
/// against the elements in `ancestors`.
///
/// `combinators[i - 1]` joins `compounds[i - 1]` and `compounds[i]`. `ancestors` holds only
/// the elements above the element that matched compound `i`.
fn matches_left(selector: &Selector, i: usize, ancestors: &[&Element]) -> bool {
    if i == 0 {
        return true; // No more compounds: the full selector matched.
    }
    let target = &selector.compounds[i - 1];
    match selector.combinators[i - 1] {
        // `a > b`: the parent (the last ancestor) must match `a`.
        Combinator::Child => match ancestors.split_last() {
            Some((parent, rest)) => {
                matches_compound(target, parent) && matches_left(selector, i - 1, rest)
            }
            // The element has no parent, so no element can match `a`.
            None => false,
        },
        // `a b`: any ancestor can match `a`. Try the nearest first.
        // If the rest of the selector fails, try an ancestor that is farther away.
        // This search goes back ("backtracks") when a choice fails.
        Combinator::Descendant => (0..ancestors.len()).rev().any(|k| {
            matches_compound(target, ancestors[k]) && matches_left(selector, i - 1, &ancestors[..k])
        }),
    }
}

/// Returns true if `element` meets all conditions of `compound`, for example `p.intro#first`.
///
/// A missing condition always passes. So `*` (no tag, no id, no class) matches every element.
fn matches_compound(compound: &Compound, element: &Element) -> bool {
    // The tag name must be the same. The HTML parser gives tag names in lowercase.
    if compound.tag.as_ref().is_some_and(|tag| *tag != element.tag) {
        return false;
    }
    // `#first` matches the element with the attribute `id="first"`.
    if compound
        .id
        .as_ref()
        .is_some_and(|id| element.id() != Some(id.as_str()))
    {
        return false;
    }
    // `.a.b` matches only if the `class` attribute contains both `a` and `b`.
    compound.classes.iter().all(|c| element.has_class(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Makes an element with the tag `tag` and the `(name, value)` pairs in `attributes`.
    fn element(tag: &str, attributes: &[(&str, &str)]) -> Element {
        Element {
            tag: tag.to_string(),
            attributes: attributes
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_string()))
                .collect(),
        }
    }

    /// Parses the selector text `text`, for example "nav > a", with the CSS parser.
    fn selector(text: &str) -> Selector {
        crate::css::parse(&format!("{text} {{}}")).rules[0].selectors[0].clone()
    }

    // Tag, `*`, class, and id conditions in one compound must all match.
    #[test]
    fn compound() {
        let p = element("p", &[("class", "intro  big"), ("id", "first")]);
        for yes in ["p", "*", ".intro", ".big.intro", "#first", "p.big#first"] {
            assert!(matches(&selector(yes), &p, &[]), "{yes}");
        }
        for no in ["div", ".other", "#second", "p.intro.other", "div.intro"] {
            assert!(!matches(&selector(no), &p, &[]), "{no}");
        }
    }

    // The descendant and child combinators check the correct ancestors.
    #[test]
    fn combinators() {
        let html = element("html", &[]);
        let nav = element("nav", &[]);
        let ul = element("ul", &[("class", "menu")]);
        let li = element("li", &[]);
        let a = element("a", &[]);
        let ancestors = [&html, &nav, &ul, &li];

        for yes in [
            "a",
            "li a",
            "nav a",
            "nav ul a",
            "li > a",
            "ul > li > a",
            "nav li > a",
            "html a",
        ] {
            assert!(matches(&selector(yes), &a, &ancestors), "{yes}");
        }
        for no in ["ul > a", "nav > a", "div a", "a a", "li nav a", ".menu > a"] {
            assert!(!matches(&selector(no), &a, &ancestors), "{no}");
        }
    }

    // The descendant search backtracks: a failed match on the nearest ancestor is not final.
    #[test]
    fn descendant_tries_farther_ancestors() {
        // For `div > p span`, the nearest <p> is not inside a <div>, but a farther one is.
        let div = element("div", &[]);
        let p1 = element("p", &[]);
        let section = element("section", &[]);
        let p2 = element("p", &[]);
        let span = element("span", &[]);
        assert!(matches(
            &selector("div > p span"),
            &span,
            &[&div, &p1, &section, &p2]
        ));
    }
}
