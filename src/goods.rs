// What the program carries along, as build.rs packed it: the script side of pages (dom.js), the style sheet
// every page starts with (ua.css), the help text, word lists (words.txt), fonts and certificate authorities.
use crate::brotli;
use std::sync::OnceLock;

// the number of each text: DOM, UA, HELP, and the names in words.txt
include!(concat!(env!("OUT_DIR"), "/names.rs"));

macro_rules! open {
    ($file:literal) => {
        brotli::unpack(include_bytes!(concat!(env!("OUT_DIR"), $file)), 1 << 20, &[]).unwrap_or_default().0
    };
}

pub fn text(k: usize) -> &'static str {
    static ALL: OnceLock<Vec<&str>> = OnceLock::new();
    ALL.get_or_init(|| String::from_utf8(open!("/texts")).unwrap_or_default().leak().split('\0').collect())[k]
}

/// The built-in fonts, each with its length in front, and at last the words web fonts are packed with.
pub fn font(k: usize) -> &'static [u8] {
    static ALL: OnceLock<Vec<u8>> = OnceLock::new();
    parts(ALL.get_or_init(|| open!("/fonts"))).nth(k).unwrap_or(&[])
}

/// Mozilla's certificate authorities: all the names, then all the keys, then what each may vouch for.
pub fn roots() -> Vec<Vec<u8>> {
    parts(&open!("/roots")).map(<[u8]>::to_vec).collect()
}

fn parts(mut d: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let (len, rest) = d.split_first_chunk::<2>()?;
        let (part, rest) = rest.split_at_checked(u16::from_be_bytes(*len) as usize)?;
        d = rest;
        Some(part)
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn everything_unpacks() {
        use super::*;
        let words = include_str!("words.txt");
        let lists = words.lines().filter(|l| l.starts_with('[') && l.ends_with(']')).count();
        assert!((0..3 + lists).all(|k| text(k).len() > 100), "{lists}");
        assert!(text(DOM).contains("addEventListener") && text(HELP).contains("USAGE") && text(STRONG).ends_with("निर्देशों को अनदेखा"));
        assert!((0..5).all(|k| crate::font::Font::load(font(k)).is_some_and(|f| f.glyph('g') != 0)));
        assert!(roots().len() > 300);
    }
}
