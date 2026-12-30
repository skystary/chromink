#!/usr/bin/env bash
# Build a native macOS Chromink.app bundle.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
PROFILE="release"
CARGO_FLAGS=(--release)
RUN_AFTER=0

for argument in "$@"; do
    case "$argument" in
        --debug)
            PROFILE="debug"
            CARGO_FLAGS=()
            ;;
        --run)
            RUN_AFTER=1
            ;;
        -h|--help)
            cat <<'EOF'
用法: ./build-macos.sh [--debug] [--run]

  --debug   构建调试版
  --run     构建完成后打开应用
EOF
            exit 0
            ;;
        *)
            echo "未知参数: $argument" >&2
            exit 2
            ;;
    esac
done

VERSION="$(awk -F'"' '/^version = / { print $2; exit }' "$ROOT/Cargo.toml")"
if [[ -z "$VERSION" ]]; then
    echo "无法从 Cargo.toml 读取版本号" >&2
    exit 1
fi

# Apple silicon only, macOS 11 and later.
if (( $(sw_vers -productVersion | cut -d. -f1) < 11 )); then
    echo "请升级到 macOS 11 或更高版本" >&2
    exit 1
fi
if [[ "$(uname -m)" != "arm64" ]]; then
    echo "只支持在 Apple 芯片的 Mac 上构建" >&2
    exit 1
fi
export MACOSX_DEPLOYMENT_TARGET=11.0

cd "$ROOT"
if [[ ${#CARGO_FLAGS[@]} -gt 0 ]]; then
    cargo build "${CARGO_FLAGS[@]}" -p chromink-ui --locked
else
    cargo build -p chromink-ui --locked
fi

if [[ "$PROFILE" == release ]]; then
    APP="$ROOT/target/release/Chromink-macOS-arm64.app"
else
    APP="$ROOT/target/debug/Chromink.app"
fi
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

cp "$ROOT/target/$PROFILE/Chromink" "$APP/Contents/MacOS/Chromink"
cp "$ROOT/ui/macos/Info.plist" "$APP/Contents/Info.plist"
cp "$ROOT/ui/Chromink.icns" "$APP/Contents/Resources/Chromink.icns"

/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" "$APP/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $VERSION" "$APP/Contents/Info.plist"

# Ad-hoc signing makes LaunchServices and local document associations behave
# consistently without requiring a developer certificate.
codesign --force --deep --sign - "$APP"
codesign --verify --strict --deep "$APP"

cp "$ROOT/docs/THIRD_PARTY_NOTICES.txt" "$ROOT/target/$PROFILE/"
if [[ "$PROFILE" == release ]]; then
    # Cargo restores these from its intermediate directory on the next build.
    rm -f "$ROOT/target/release/Chromink" "$ROOT/target/release/Chromink.d"
    rmdir "$ROOT/target/release/examples" 2>/dev/null || true
fi
echo "应用包: $APP"
if [[ "$RUN_AFTER" == "1" ]]; then
    open "$APP"
fi
