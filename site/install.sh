#!/bin/sh
# Installs Kurt, a workbench for reading, writing and verifying cryptography
# papers: https://kurt.expert
#
#   curl -fsSL https://kurt.expert/install.sh | sh
#
# Downloads the build for this system, checks it against the published
# SHA-256 and puts `kurt` in $KURT_INSTALL_DIR (default ~/.local/bin).
# KURT_DOWNLOAD overrides where builds are fetched from.

set -eu

BASE="${KURT_DOWNLOAD:-https://kurt.expert/download}"
DIR="${KURT_INSTALL_DIR:-$HOME/.local/bin}"

say() { printf '%s\n' "$*"; }
fail() { printf 'kurt install: %s\n' "$*" >&2; exit 1; }

case "$(uname -s)" in
  Darwin) os=apple-darwin ;;
  Linux) os=unknown-linux-gnu ;;
  *) fail "no build for $(uname -s); build from source with cargo instead" ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) arch=x86_64 ;;
  arm64 | aarch64) arch=aarch64 ;;
  *) fail "no build for $(uname -m)" ;;
esac
target="$arch-$os"
# Apple silicon running a shell under Rosetta still gets the native build.
if [ "$os" = apple-darwin ] && [ "$arch" = x86_64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = 1 ]; then
  target=aarch64-apple-darwin
fi
if [ "$target" = aarch64-unknown-linux-gnu ]; then
  fail "no build for Linux on ARM yet; build from source with cargo instead"
fi

if command -v curl >/dev/null 2>&1; then
  fetch() { curl -fsSL "$1" -o "$2"; }
elif command -v wget >/dev/null 2>&1; then
  fetch() { wget -qO "$2" "$1"; }
else
  fail "curl or wget is needed"
fi
if command -v sha256sum >/dev/null 2>&1; then
  sha() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null 2>&1; then
  sha() { shasum -a 256 "$1" | cut -d' ' -f1; }
else
  fail "sha256sum or shasum is needed to check the download"
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT INT TERM
file="kurt-$target.tar.gz"

say "Downloading Kurt for $target…"
fetch "$BASE/$file" "$tmp/$file" || fail "could not download $BASE/$file"
fetch "$BASE/SHA256SUMS" "$tmp/SHA256SUMS" || fail "could not download the checksums"
want="$(grep " $file\$" "$tmp/SHA256SUMS" | cut -d' ' -f1)"
[ -n "$want" ] || fail "no checksum published for $file"
got="$(sha "$tmp/$file")"
[ "$want" = "$got" ] || fail "checksum mismatch for $file (expected $want, got $got)"

tar -xzf "$tmp/$file" -C "$tmp"
[ -f "$tmp/kurt" ] || fail "the archive does not contain kurt"
mkdir -p "$DIR"
# Replace atomically, so that a running kurt is not disturbed.
cp "$tmp/kurt" "$DIR/.kurt.new"
chmod 755 "$DIR/.kurt.new"
mv -f "$DIR/.kurt.new" "$DIR/kurt"

say "Installed $("$DIR/kurt" --version 2>/dev/null || echo kurt) to $DIR/kurt"
case ":$PATH:" in
  *":$DIR:"*) ;;
  *) say ""
     say "$DIR is not on your PATH. Add it, e.g. for zsh:"
     say "  echo 'export PATH=\"$DIR:\$PATH\"' >> ~/.zshrc" ;;
esac
say ""
say "Open a folder of papers:   kurt ~/papers"
command -v pdftotext >/dev/null 2>&1 || say "For the best reading of PDFs, install poppler (pdftotext): brew install poppler, or apt install poppler-utils"
