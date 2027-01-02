// Packs what the program carries along (see src/goods.rs) with brotli, which src/brotli.rs unpacks.
// That is a third of the size for texts, and the fonts take 7 KB less in one piece than each by itself.
use std::{env, fs, path::PathBuf};

fn pack(name: &str, d: &[u8]) {
    // (brotli's own word list would help a little, but it takes too long to unpack)
    let how = brotli::enc::BrotliEncoderParams { quality: 11, lgwin: 18, size_hint: d.len(), use_dictionary: false, ..Default::default() };
    let mut out = vec![];
    brotli::BrotliCompress(&mut &*d, &mut out, &how).unwrap();
    fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join(name), out).unwrap();
}

/// Puts a part into `all`, with its length in front.
fn add(all: &mut Vec<u8>, part: &[u8]) {
    all.extend(u16::try_from(part.len()).unwrap().to_be_bytes());
    all.extend(part);
}

/// A font as it is, except that the part that was packed is not packed anymore.
fn open_font(d: &[u8]) -> Vec<u8> {
    let u = |at: usize, n: usize| d[at..at + n].iter().fold(0, |v, b| v << 8 | *b as usize);
    let mut at = 48;
    for _ in 0..u(12, 2) {
        let (kind, tag) = (d[at] >> 6, d[at] & 63);
        at += if tag == 63 { 5 } else { 1 };
        // a table that was changed to pack better has two lengths
        let changed = kind != if matches!(tag, 10 | 11) { 3 } else { 0 };
        for _ in 0..1 + changed as usize {
            while d[at] > 127 {
                at += 1;
            }
            at += 1;
        }
    }
    let mut out = [b"wOF0", &d[4..at]].concat();
    brotli::BrotliDecompress(&mut &d[at..at + u(20, 4)], &mut out).unwrap();
    out
}

fn main() {
    println!("cargo:rerun-if-changed=src");
    let read = |name: &str| fs::read_to_string(name).unwrap();
    // Indentation, blank lines and comment lines cost ~2 KB even packed. Trimming lines is
    // only safe while no string spans lines, so template literals are not allowed here.
    let lean = |s: &str| s.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).collect::<Vec<_>>().join("\n");
    let dom = lean(&read("src/dom.js"));
    assert!(!dom.contains('`'), "src/dom.js: template literals would be changed by line trimming");
    let (mut names, mut texts) = (vec!["DOM", "UA", "HELP"], vec![dom, lean(&read("src/ua.css")), read("src/help.txt")]);
    let words = read("src/words.txt");
    for l in words.lines().filter(|l| !l.is_empty() && !l.starts_with("//")) {
        if let Some(name) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')).filter(|l| l.bytes().all(|c| c.is_ascii_uppercase() || c == b'_')) {
            names.push(name);
            texts.push(String::new());
            continue;
        }
        let t = texts.last_mut().unwrap();
        if !t.is_empty() && !t.ends_with('^') {
            t.push(' ');
        }
        t.push_str(l);
    }
    pack("texts", texts.join("\0").as_bytes());
    let names: String = names.iter().enumerate().map(|(k, n)| format!("pub const {n}: usize = {k};\n")).collect();
    fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join("names.rs"), names).unwrap();

    let mut fonts = vec![];
    for name in ["sans", "sans-bold", "serif", "serif-bold", "mono"] {
        add(&mut fonts, &open_font(&fs::read(format!("src/fonts/{name}.woff2")).unwrap()));
    }
    add(&mut fonts, &fs::read("src/fonts/words.bin").unwrap());
    pack("fonts", &fonts);

    let mut roots = vec![];
    for k in 0..3 {
        for a in webpki_roots::TLS_SERVER_ROOTS {
            add(&mut roots, [Some(&a.subject), Some(&a.subject_public_key_info), a.name_constraints.as_ref()][k].map_or(&[][..], |p| p.as_ref()));
        }
    }
    pack("roots", &roots);

    // Windows gives a program 1 MB of stack, and scripts may use that much by themselves
    if env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
}
