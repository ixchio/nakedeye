// Packs the page-model script (src/dom.js) with deflate so it costs ~15 KB in the binary, not ~55 KB.
fn main() {
    println!("cargo:rerun-if-changed=src/dom.js");
    let src = std::fs::read("src/dom.js").expect("src/dom.js");
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(&src, 10);
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("dom.js.z");
    std::fs::write(out, packed).unwrap();
}
