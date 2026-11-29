// mupdf-sys links "stdc++" for its bundled Tesseract on every non-macOS
// target. On Android that is only a tiny system stub without the C++
// standard library, so the app would fail to load with "cannot locate symbol
// std::__ndk1::...". Link the NDK's real C++ runtime instead; the Android
// bundler then ships libc++_shared.so next to our library.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-lib=dylib=c++_shared");
    }
}
