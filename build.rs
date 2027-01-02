// Packs the page-model script (src/dom.js) so it costs ~30 KB in the binary, not ~110 KB.
fn main() {
    println!("cargo:rerun-if-changed=src/dom.js");
    let src = std::fs::read_to_string("src/dom.js").expect("src/dom.js");
    // Indentation, blank lines and comment lines cost ~2 KB even packed. Trimming lines is
    // only safe while no string spans lines, so template literals are not allowed here.
    let lean: Vec<&str> = src.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).collect();
    let lean = lean.join("\n");
    assert!(!lean.contains('`'), "src/dom.js: template literals would be changed by line trimming");
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(lean.as_bytes(), 10);
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("dom.js.z");
    std::fs::write(out, packed).unwrap();
    // Windows gives a program 1 MB of stack, and scripts may use that much by themselves
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
}
