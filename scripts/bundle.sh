#!/usr/bin/env bash
# Builds Transfer.app into ./build: the release binary, Info.plist (LSUIElement, so no Dock
# icon) and the app icon, signed ad hoc. A bundle is what Launch at Login needs.
#
#   scripts/bundle.sh            build build/Transfer.app
#   scripts/bundle.sh --install  also copy it to /Applications and open it
#   scripts/bundle.sh --help
#
# Builds with the toolchain in rust-toolchain.toml (the session's RUSTUP_TOOLCHAIN is unset).
# Set CARGO_TARGET_DIR to build elsewhere; extra cargo flags go in CARGO_FLAGS
# (e.g. CARGO_FLAGS="--features snapshot" keeps --snapshot working in the release app).

set -u

main() {
  local install=0
  for arg in "$@"; do
    case "$arg" in
      --install) install=1 ;;
      -h|--help) sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//'; return 0 ;;
      *) echo "unknown option: $arg (see --help)" >&2; return 2 ;;
    esac
  done

  local root
  root="$(cd "$(dirname "$0")/.." && pwd)"
  cd "$root" || return 1
  local target="${CARGO_TARGET_DIR:-$root/target}"

  echo "  Building release binary…"
  # shellcheck disable=SC2086
  if ! env -u RUSTUP_TOOLCHAIN CARGO_TARGET_DIR="$target" cargo build --release ${CARGO_FLAGS:-}; then
    echo "  ✗ cargo build failed" >&2
    return 1
  fi

  if [ ! -f Resources/AppIcon.icns ]; then
    echo "  Rendering the app icon…"
    swift scripts/make-icon.swift Resources/AppIcon.icns || { echo "  ✗ icon failed" >&2; return 1; }
  fi

  local app="build/Transfer.app"
  rm -rf "$app"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  cp "$target/release/Transfer" "$app/Contents/MacOS/Transfer"
  cp Resources/Info.plist "$app/Contents/Info.plist"
  cp Resources/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"
  if ! codesign --force --sign - "$app" >/dev/null 2>&1; then
    echo "  ✗ codesign failed" >&2
    return 1
  fi
  echo "  ✓ Built $root/$app"

  if [ "$install" = 1 ]; then
    pkill -x Transfer >/dev/null 2>&1
    rm -rf /Applications/Transfer.app
    cp -R "$app" /Applications/Transfer.app
    open /Applications/Transfer.app
    echo "  ✓ Installed /Applications/Transfer.app"
  fi
  return 0
}

main "$@"
