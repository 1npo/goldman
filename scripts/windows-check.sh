#!/usr/bin/env bash
# Builds, lints, and tests goldman for Windows (x86_64-pc-windows-gnu) on a Debian
# machine, running the test binaries under Wine. CI uses the MSVC target on a real
# Windows runner; this is close, not identical (file locking and permissions can differ).
#
#   scripts/windows-check.sh setup   install the cross compiler and Wine (needs sudo), once
#   scripts/windows-check.sh clippy  the Windows lint job
#   scripts/windows-check.sh test    guard, unit, and integration tests under Wine
#
# Builds run under the machine's build cap (scripts/capped.sh): a hard memory limit, no
# swap, low priority. The Windows build (OpenSSL, aws-lc) is as heavy as the Linux one.
set -euo pipefail
cd "$(dirname "$0")/.."

target=x86_64-pc-windows-gnu
capped() {
  scripts/capped.sh "$@"
}

case "${1:-}" in
  setup)
    rustup target add "$target"
    # Cross C compiler (aws-lc-sys needs it) and Wine to run the .exe test binaries.
    sudo apt update
    sudo apt install -y gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64 wine wine64
    # Rust's windows-gnu target expects the POSIX-threads flavour of mingw.
    sudo update-alternatives --set x86_64-w64-mingw32-gcc /usr/bin/x86_64-w64-mingw32-gcc-posix
    sudo update-alternatives --set x86_64-w64-mingw32-g++ /usr/bin/x86_64-w64-mingw32-g++-posix
    # Create the Wine prefix once (headless; the first run takes a minute).
    WINEDEBUG=-all wineboot --init
    echo "== windows-check: setup done"
    ;;
  clippy)
    capped cargo clippy --target "$target" --all-targets --all-features --locked -- -D warnings
    capped cargo clippy --target "$target" -p goldman --all-targets --no-default-features --locked -- -D warnings
    ;;
  test)
    export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine WINEDEBUG=-all TZ=UTC
    # The test binaries are in deps/, and WebView2Loader.dll is one folder up.
    # Absolute, because cargo runs each test binary from its crate's folder.
    WINEPATH="$(realpath -m "${CARGO_TARGET_DIR:-target}")/$target/debug${WINEPATH:+;$WINEPATH}"
    export WINEPATH
    capped cargo test --target "$target" --locked --test guard --test unit --test integration
    ;;
  *)
    echo "usage: $0 setup|clippy|test" >&2
    exit 2
    ;;
esac
