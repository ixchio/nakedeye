// Pictures: how big they are, and what is in them.

fn be(d: &[u8], at: usize, n: usize) -> usize {
    (0..n).fold(0, |v, k| v << 8 | d.get(at + k).copied().unwrap_or(0) as usize)
}
fn le(d: &[u8], at: usize, n: usize) -> usize {
    (0..n).rev().fold(0, |v, k| v << 8 | d.get(at + k).copied().unwrap_or(0) as usize)
}

/// Width, height, and one divided by the other, without reading the whole file.
pub fn size(d: &[u8]) -> [Option<f32>; 3] {
    let fixed = |w: usize, h: usize| if w * h == 0 { [None; 3] } else { [Some(w as f32), Some(h as f32), Some(w as f32 / h as f32)] };
    if d.starts_with(b"\x89PNG") {
        return fixed(be(d, 16, 4), be(d, 20, 4));
    }
    if d.starts_with(b"GIF8") {
        return fixed(le(d, 6, 2), le(d, 8, 2));
    }
    if d.starts_with(b"\xff\xd8") {
        let mut at = 2;
        while at + 9 < d.len() {
            if d[at] != 255 {
                at += 1;
                continue;
            }
            match d[at + 1] {
                0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => return fixed(be(d, at + 7, 2), be(d, at + 5, 2)),
                0xff => at += 1,
                0x01 | 0xd0..=0xd8 => at += 2,
                _ => at += 2 + be(d, at + 2, 2).max(2),
            }
        }
        return [None; 3];
    }
    if d.starts_with(b"RIFF") && d.get(8..12) == Some(b"WEBP") {
        return match d.get(12..16) {
            Some(b"VP8X") => fixed(le(d, 24, 3) + 1, le(d, 27, 3) + 1),
            Some(b"VP8L") => {
                let v = le(d, 21, 4);
                fixed((v & 0x3fff) + 1, (v >> 14 & 0x3fff) + 1)
            }
            _ => fixed(le(d, 26, 2) & 0x3fff, le(d, 28, 2) & 0x3fff),
        };
    }
    let text = String::from_utf8_lossy(&d[..d.len().min(8000)]);
    match text.find("<svg").and_then(|a| Some(&text[a..a + text[a..].find('>')?])) {
        Some(tag) => drawn(&|name| {
            let a = tag.match_indices(name).find(|m| tag[..m.0].ends_with(char::is_whitespace) && tag[m.0 + name.len()..].trim_start().starts_with('='))?.0;
            let v = tag[a + name.len()..].trim_start()[1..].trim_start();
            let q = v.chars().next().filter(|q| matches!(q, '"' | '\''))?;
            v[1..].split(q).next().map(|s| s.to_string())
        }),
        None => [None; 3],
    }
}

/// The same for a drawing, from what its first tag says.
pub fn drawn(attr: &dyn Fn(&str) -> Option<String>) -> [Option<f32>; 3] {
    let side = |k: &str| attr(k).filter(|v| !v.contains('%')).and_then(|v| crate::css::px(v.trim(), 16.0)).filter(|v| *v > 0.0);
    let (w, h) = (side("width"), side("height"));
    let seen: Vec<f32> = attr("viewBox").unwrap_or_default().split([' ', ',']).filter_map(|x| x.parse().ok()).collect();
    let shape = if let [_, _, w, h] = seen[..] { (w * h > 0.0).then(|| w / h) } else { None };
    [w, h, w.zip(h).map(|(w, h)| w / h).or(shape)]
}
