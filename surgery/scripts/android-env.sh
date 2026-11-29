# Source this file to cross-compile Rust (and MuPDF's C code) for the Pad 3.
#   source surgery/scripts/android-env.sh
# Needs ANDROID_HOME (defaults to ~/android-sdk) with NDK r28c installed.

export ANDROID_HOME="${ANDROID_HOME:-$HOME/android-sdk}"
export NDK_VERSION="${NDK_VERSION:-28.2.13676358}"
export NDK_HOME="$ANDROID_HOME/ndk/$NDK_VERSION"
export ANDROID_NDK_HOME="$NDK_HOME"
# Android 8.0 (API 26) is the floor MuPDF and Tauri both build against cleanly.
export ANDROID_API="${ANDROID_API:-26}"

_tc="$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64"
_bin="$_tc/bin"

export CC_aarch64_linux_android="$_bin/aarch64-linux-android${ANDROID_API}-clang"
export CXX_aarch64_linux_android="$_bin/aarch64-linux-android${ANDROID_API}-clang++"
export AR_aarch64_linux_android="$_bin/llvm-ar"
export RANLIB_aarch64_linux_android="$_bin/llvm-ranlib"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
# Without this, bindgen reads the build machine's /usr/include and fails.
export BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android="--sysroot=$_tc/sysroot --target=aarch64-linux-android${ANDROID_API}"

# x86_64 is only for the CI emulator smoke test, never shipped.
export CC_x86_64_linux_android="$_bin/x86_64-linux-android${ANDROID_API}-clang"
export CXX_x86_64_linux_android="$_bin/x86_64-linux-android${ANDROID_API}-clang++"
export AR_x86_64_linux_android="$_bin/llvm-ar"
export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$CC_x86_64_linux_android"
export BINDGEN_EXTRA_CLANG_ARGS_x86_64_linux_android="--sysroot=$_tc/sysroot --target=x86_64-linux-android${ANDROID_API}"

unset _tc _bin
