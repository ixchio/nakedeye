// Browser build of the shield: same engine, no network (the page hands us HTML).
use std::cell::RefCell;

thread_local! { static OUT: RefCell<Vec<u8>> = RefCell::new(Vec::new()); }

#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

#[unsafe(no_mangle)]
pub extern "C" fn dealloc(p: *mut u8, len: usize) {
    unsafe { drop(Vec::from_raw_parts(p, 0, len)) }
}

fn js(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

#[unsafe(no_mangle)]
pub extern "C" fn shield(hp: *const u8, hl: usize, cp: *const u8, cl: usize) -> *const u8 {
    let html = unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(hp, hl)) };
    let css = unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(cp, cl)) };
    let p = nakedeye::shield_html(html, css);
    let mut o = String::from("{");
    o.push_str(&format!("\"title\":{},\"text\":{},\"items\":{},\"removed\":[", js(&p.title), js(&p.text), p.items.len()));
    for (i, r) in p.removed.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        o.push_str(&format!("{{\"reason\":{},\"text\":{},\"ai\":{}}}", js(&r.reason), js(&r.text), r.suspicious.as_deref().map(js).unwrap_or("null".into())));
    }
    o.push_str("],\"flags\":[");
    o.push_str(&p.visible_flags.iter().map(|f| js(f)).collect::<Vec<_>>().join(","));
    o.push_str("]}");
    give(o.into_bytes())
}

/// The page as a PNG file, `wide` CSS pixels across: as people see it, or as an X-ray.
#[unsafe(no_mangle)]
pub extern "C" fn draw(hp: *const u8, hl: usize, wide: u32, xray: u32) -> *const u8 {
    let html = unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(hp, hl)) };
    give(nakedeye::draw_html(html, wide, xray != 0))
}

fn give(d: Vec<u8>) -> *const u8 {
    OUT.with(|b| {
        let mut b = b.borrow_mut();
        *b = d;
        b.as_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn out_len() -> usize {
    OUT.with(|b| b.borrow().len())
}
