#!/usr/bin/env bash
# Builds the phone app: first the Rust part, then the app around it. Works on Windows (Git Bash), Linux and macOS.
# Usage: android/build.sh [debug|release] [install]
#   debug    also runs on emulators
#   install  puts it on the phone connected by USB
# Needs Rust, a JDK (17 or newer) and the Android SDK with an NDK. See CONTRIBUTING.md.
set -euo pipefail
cd "$(dirname "$0")/.."
KIND="${1:-debug}"; ROOT="$PWD"
case "$(uname -s)" in
  MINGW*|MSYS*) HOST=windows-x86_64; CMD=.cmd; EXE=.exe; ROOT="$(cygpath -m "$PWD")"; SDK="$(cygpath -m "${ANDROID_HOME:-$LOCALAPPDATA/Android/Sdk}")" ;;
  Darwin) HOST=darwin-x86_64; CMD=; EXE=; SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}" ;;
  *) HOST=linux-x86_64; CMD=; EXE=; SDK="${ANDROID_HOME:-$HOME/Android/Sdk}" ;;
esac
[ -d "$SDK/ndk" ] || { echo "No Android NDK in $SDK/ndk. Install one with Android Studio (SDK Manager, SDK Tools, NDK)."; exit 1; }
NDK="$SDK/ndk/$(ls "$SDK/ndk" | sort -V | tail -1)/toolchains/llvm/prebuilt/$HOST/bin"
if [ -z "${JAVA_HOME:-}" ] && ! command -v java > /dev/null; then echo "No Java found. Install a JDK (17 or newer) and set JAVA_HOME to its folder."; exit 1; fi
export ANDROID_HOME="$SDK" CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

part() { # Rust's name, the NDK's name, Android's name
  local v="${1//-/_}"
  rustup target list --installed | grep -qx "$1" || rustup target add "$1"
  env "CARGO_TARGET_$(echo "$v" | tr '[:lower:]' '[:upper:]')_LINKER=$NDK/${2}29-clang$CMD" "CC_$v=$NDK/clang$EXE" "CFLAGS_$v=--target=${2}29" "AR_$v=$NDK/llvm-ar$EXE" \
    cargo build -p camcore-android --release --locked --target "$1"
  mkdir -p "android/app/src/main/jniLibs/$3"
  cp "$CARGO_TARGET_DIR/$1/release/libcamcore_android.so" "android/app/src/main/jniLibs/$3/"
}
part aarch64-linux-android aarch64-linux-android arm64-v8a
if [ "$KIND" = debug ]; then part x86_64-linux-android x86_64-linux-android x86_64
else part armv7-linux-androideabi armv7a-linux-androideabi armeabi-v7a; fi

mkdir -p android/app/src/main/assets && cp CREDITS.txt android/app/src/main/assets/credits.txt
sh android/gradlew -p android --console=plain ":app:assemble$([ "$KIND" = debug ] && echo Debug || echo Release)"
APK="android/app/build/outputs/apk/$KIND/app-$KIND.apk"
[ -f "$APK" ] || { APK="${APK%.apk}-unsigned.apk"; echo "Not signed, so no phone installs it. For a release, set CCTV_MANAGER_KEYSTORE and CCTV_MANAGER_KEY_PASSWORD."; }
ls -l "$APK"
[ "${2:-}" != install ] || "$SDK/platform-tools/adb$EXE" install -r "$APK"
