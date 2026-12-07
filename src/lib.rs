pub mod css;
pub mod guard;
pub mod page;
pub mod parse;
pub mod weburl;

/// Run the shield on raw HTML (plus any extra CSS) and return what an agent should read.
pub fn shield_html(html: &str, extra_css: &str) -> page::Page {
    let doc = page::parse(html);
    let mut sheet = css::Sheet::default();
    sheet.add_css(extra_css);
    let (_, inline) = page::stylesheets(&doc);
    sheet.add_css(&inline);
    page::render(&doc, &sheet)
}
