#!/bin/sh
# Installs the latest odn release binary.
#   curl -fsSL https://raw.githubusercontent.com/Popoch39/open_deez_nuts/main/install.sh | sh
# ODN_VERSION picks a release tag (default: the latest), ODN_INSTALL_DIR where
# the binary goes (default: ~/.local/bin).
set -eu

repo="Popoch39/open_deez_nuts"
install_dir="${ODN_INSTALL_DIR:-$HOME/.local/bin}"

fail() {
    echo "odn install: $*" >&2
    exit 1
}

[ "$(uname -s)" = "Linux" ] || fail "only Linux is supported; use cargo install elsewhere"
case "$(uname -m)" in
    x86_64 | amd64) target="x86_64-unknown-linux-gnu" ;;
    aarch64 | arm64) target="aarch64-unknown-linux-gnu" ;;
    *) fail "no prebuilt binary for $(uname -m); use cargo install instead" ;;
esac

if [ -n "${ODN_VERSION:-}" ]; then
    base="https://github.com/$repo/releases/download/$ODN_VERSION"
else
    base="https://github.com/$repo/releases/latest/download"
fi
archive="odn-$target.tar.gz"

command -v curl > /dev/null || fail "curl is required"
command -v sha256sum > /dev/null || fail "sha256sum is required"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

echo "Downloading $base/$archive"
curl -fsSL -o "$tmp/$archive" "$base/$archive" || fail "download failed"
curl -fsSL -o "$tmp/$archive.sha256" "$base/$archive.sha256" || fail "checksum download failed"
(cd "$tmp" && sha256sum -c --quiet "$archive.sha256") || fail "checksum mismatch"

tar -xzf "$tmp/$archive" -C "$tmp" odn
mkdir -p "$install_dir"
install -m 755 "$tmp/odn" "$install_dir/odn"
echo "Installed odn to $install_dir/odn"

case ":$PATH:" in
    *":$install_dir:"*) ;;
    *) echo "Add $install_dir to your PATH to run odn." ;;
esac
if ! ldconfig -p 2> /dev/null | grep -q libasound.so.2; then
    echo "odn needs the ALSA library at runtime (alsa-lib / libasound2)."
fi
