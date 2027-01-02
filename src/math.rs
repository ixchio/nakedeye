// The C library that the Linux build carries along is quick at exp, log and pow because it has 13 KB of
// tables for them. These do without, and come from the same old FreeBSD code that Chrome's do.
macro_rules! instead {
    ($($name:ident($($x:ident),*))*) => { $(
        #[unsafe(no_mangle)]
        extern "C" fn $name($($x: f64),*) -> f64 {
            libm::$name($($x),*)
        }
    )* };
}

instead! { exp(x) log(x) log2(x) pow(x, y) }
