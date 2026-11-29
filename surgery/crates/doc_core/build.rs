// mupdf-sys links "stdc++" for its bundled Tesseract on every non-macOS
// target. On Android that is only a tiny system stub without the C++
// standard library, so the app would fail to load with "cannot locate symbol
// std::__ndk1::...".
//
// Link the NDK's C++ runtime statically instead. It ends up inside our one
// native library (about 1 MB) rather than as a separate libc++_shared.so
// (9 MB as the NDK ships it, with debug info). The NDK linker (lld) resolves
// archives in any order, so it does not matter that MuPDF comes later on the
// link line. `-bundle` leaves the archive for the final link, where clang
// finds it in the NDK sysroot.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-lib=static:-bundle=c++_static");
        println!("cargo:rustc-link-lib=static:-bundle=c++abi");
    }
}
