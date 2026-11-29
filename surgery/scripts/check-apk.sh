#!/usr/bin/env bash
# Checks a built APK for problems that only show up on the tablet:
#   1. every native library it needs is an Android system library or is
#      shipped inside the APK (otherwise: crash at launch, "library not found"
#      or "cannot locate symbol");
#   2. it holds arm64-v8a code only (the Pad 3), nothing extra;
#   3. no analytics or session-recording scripts came back.
#
# Usage: surgery/scripts/check-apk.sh <app.apk>
# Needs ANDROID_HOME with NDK (see android-env.sh).
set -euo pipefail

APK="$1"
NDK_BIN="${NDK_HOME:?source surgery/scripts/android-env.sh first}/toolchains/llvm/prebuilt/linux-x86_64/bin"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
unzip -q "$APK" -d "$WORK"
fail=0

# Libraries every Android 8+ device provides (NDK stable system libraries).
SYSTEM_LIBS="libc.so libm.so libdl.so liblog.so libandroid.so libz.so libstdc++.so \
libGLESv2.so libGLESv3.so libEGL.so libjnigraphics.so libOpenSLES.so libmediandk.so \
libvulkan.so libaaudio.so libcamera2ndk.so libnativewindow.so libsync.so libbinder_ndk.so"

abis="$(ls "$WORK/lib" 2>/dev/null || true)"
if [[ "$abis" != "arm64-v8a" ]]; then
  echo "FAIL: expected only arm64-v8a native code, found: ${abis:-none}"
  fail=1
fi

shipped="$(ls "$WORK/lib/arm64-v8a" 2>/dev/null || true)"
for so in "$WORK"/lib/arm64-v8a/*.so; do
  for need in $("$NDK_BIN/llvm-readelf" -d "$so" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p'); do
    if [[ " $SYSTEM_LIBS " == *" $need "* ]] || grep -qx "$need" <<<"$shipped"; then
      continue
    fi
    echo "FAIL: $(basename "$so") needs $need, which is neither a system library nor in the APK"
    fail=1
  done
  # libc++ symbols must come from a shipped libc++_shared.so; the system
  # libstdc++.so stub does not provide them.
  if "$NDK_BIN/llvm-nm" -D --undefined-only "$so" | grep -q '__ndk1' \
     && ! grep -qx "libc++_shared.so" <<<"$shipped"; then
    echo "FAIL: $(basename "$so") uses the C++ standard library but libc++_shared.so is not in the APK"
    fail=1
  fi
done

if grep -rqE "googletagmanager\.com|clarity\.ms" "$WORK/assets" 2>/dev/null; then
  echo "FAIL: analytics or session-recording scripts are in the APK assets"
  fail=1
fi

size_mb=$(( $(stat -c %s "$APK") / 1048576 ))
echo "APK size: ${size_mb} MB; native libs: $(echo "$shipped" | tr '\n' ' ')"
[[ $fail -eq 0 ]] && echo "APK checks passed"
exit $fail
