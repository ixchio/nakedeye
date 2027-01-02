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
pub mod style;
pub mod svg;
pub mod text;
#[doc(hidden)]
pub mod webp;
pub mod weburl;
pub mod xray;

fn read(html: &str, extra_css: &str, full: bool) -> (page::Doc, css::Sheet) {
    let doc = page::parse(html);
    let mut sheet = css::Sheet::default();
    sheet.full = full;
    sheet.add_css(extra_css);
    for s in page::stylesheets(&doc) {
        if let page::Source::Text(t) = s {
            sheet.add_css(&t);
        }
    }
    (doc, sheet)
}

/// Run the shield on raw HTML (plus any extra CSS) and return what an agent should read.
pub fn shield_html(html: &str, extra_css: &str) -> page::Page {
    let (doc, sheet) = read(html, extra_css, false);
    page::render(&doc, &sheet)
}

/// Draw raw HTML, `wide` CSS pixels across, as people see it or as an X-ray: a PNG file.
/// It uses only what is written into the page itself: no files, no network.
pub fn draw_html(html: &str, wide: u32, xray: bool) -> Vec<u8> {
    css::WIDE.store(wide.clamp(200, 2000), std::sync::atomic::Ordering::Relaxed);
    let (doc, sheet) = read(html, "", true);
    let page = page::render(&doc, &sheet);
    let mut get = |fonts: &[std::rc::Rc<str>], _: &[std::rc::Rc<str>]| fonts.iter().map(|u| image::inline(u)).collect();
    let view = shot::View { xray: xray.then_some(("", "")), ..Default::default() };
    shot::Scene::new(&doc, &sheet, false, &mut get).png(&page, &view).png
}
