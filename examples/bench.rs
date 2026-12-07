// cargo run --release --example bench -- page.html
fn main() {
    let p = std::env::args().nth(1).expect("html file");
    let html = std::fs::read_to_string(&p).unwrap();
    let t = std::time::Instant::now();
    let n = 20;
    let mut out = 0;
    for _ in 0..n {
        out = nakedeye::shield_html(&html, "").text.len();
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
    println!("{} KB of HTML -> {} KB of text in {:.1} ms", html.len() / 1024, out / 1024, ms);
}
