#!/bin/bash
# Ahenk derleme: Rust (build-std) → libahenk.so → APK (kendi paketleyicimizle)
set -e
cd "$(dirname "$0")"
export RUSTC_BOOTSTRAP=1 CC_aarch64_linux_android="clang-18 --target=aarch64-linux-android28" AR_aarch64_linux_android=llvm-ar-18
cargo build --release
python3 android/build_apk.py "${CARGO_TARGET_DIR:-target}/aarch64-linux-android/release/libahenk.so" android/icon.png "${1:-Ahenk.apk}"
