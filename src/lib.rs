mod brotli;
pub mod css;
pub mod font;
pub mod goods;
pub mod guard;
pub mod image;
pub mod json;
pub mod layout;
pub mod pack;
pub mod page;
pub mod paint;
pub mod parse;
pub mod pdf;
pub mod raster;
pub mod shot;
mod squeeze;
pub mod style;
pub mod svg;
pub mod text;
#[doc(hidden)]
pub mod webp;
pub mod weburl;
pub mod xray;

/// Run the shield on raw HTML (plus any extra CSS) and return what an agent should read.
pub fn shield_html(html: &str, extra_css: &str) -> page::Page {
    let doc = page::parse(html);
    let mut sheet = css::Sheet::default();
    sheet.add_css(extra_css);
    for s in page::stylesheets(&doc) {
        if let page::Source::Text(t) = s {
            sheet.add_css(&t);
        }
    }
    page::render(&doc, &sheet)
}
