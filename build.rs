// Packs what the program carries along: the page-model script (src/dom.js, ~30 KB and not ~110 KB) and
// Mozilla's list of certificate authorities (~40 KB and not ~58 KB).
fn main() {
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let pack = |name: &str, d: &[u8]| std::fs::write(out.join(name), miniz_oxide::deflate::compress_to_vec_zlib(d, 10)).unwrap();
    println!("cargo:rerun-if-changed=src/dom.js");
    let src = std::fs::read_to_string("src/dom.js").expect("src/dom.js");
    // Indentation, blank lines and comment lines cost ~2 KB even packed. Trimming lines is
    // only safe while no string spans lines, so template literals are not allowed here.
    let lean: Vec<&str> = src.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).collect();
    let lean = lean.join("\n");
    assert!(!lean.contains('`'), "src/dom.js: template literals would be changed by line trimming");
    pack("dom.js.z", lean.as_bytes());
    // all the names, then all the keys, then what each may vouch for (most: anything), with their lengths
    let mut data = vec![];
    for k in 0..3 {
        for a in webpki_roots::TLS_SERVER_ROOTS {
            let part = [Some(&a.subject), Some(&a.subject_public_key_info), a.name_constraints.as_ref()][k].map_or(&[][..], |p| p.as_ref());
            data.extend((part.len() as u16).to_be_bytes());
            data.extend(part);
        }
    }
    pack("roots.z", &data);
    // Windows gives a program 1 MB of stack, and scripts may use that much by themselves
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
}
