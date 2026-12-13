#!/usr/bin/env bash
# Fetches the pinned Zig toolchain and libghostty-vt release, verifies their
# checksums, and builds libghostty-vt (static + shared, headers, pkg-config)
# into vendor/prefix. Nothing is installed outside this repository.
set -euo pipefail

ZIG_VERSION=0.17.1
ZIG_SHA256_x86_64=3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a
ZIG_SHA256_aarch64=a1546d5646eb184437918d6635ca6b762a0e889eac09cef720ee7a1ed3fe7795
VT_VERSION=1.0.2
VT_SHA256=1dcafa8a3357f3a6bbf4f2696e61de611400c5469518716793dfffd35f008b3e

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
vendor="$root/vendor"
arch=$(uname -m)
case $arch in
  x86_64) ZIG_SHA256=$ZIG_SHA256_x86_64 ;;
  aarch64) ZIG_SHA256=$ZIG_SHA256_aarch64 ;;
  *) echo "no Zig checksum is pinned for $arch; add one" >&2; exit 1 ;;
esac

fetch() { # url sha256 dest
  local url=$1 sha=$2 dest=$3
  if [ ! -f "$dest" ] || ! echo "$sha  $dest" | sha256sum -c --status; then
    curl -fsSL --retry 3 -o "$dest" "$url"
    echo "$sha  $dest" | sha256sum -c
  fi
}

mkdir -p "$vendor/dl"

zig_dir="$vendor/zig-$ZIG_VERSION"
if [ ! -x "$zig_dir/zig" ]; then
  fetch "https://ziglang.org/download/$ZIG_VERSION/zig-$arch-linux-$ZIG_VERSION.tar.xz" \
    "$ZIG_SHA256" "$vendor/dl/zig-$ZIG_VERSION.tar.xz"
  mkdir -p "$zig_dir"
  tar -xJf "$vendor/dl/zig-$ZIG_VERSION.tar.xz" -C "$zig_dir" --strip-components=1
fi

src_dir="$vendor/libghostty-vt-$VT_VERSION"
if [ ! -f "$src_dir/build.zig" ]; then
  fetch "https://release.files.ghostty.org/libghostty-vt/$VT_VERSION/libghostty-vt-$VT_VERSION.tar.gz" \
    "$VT_SHA256" "$vendor/dl/libghostty-vt-$VT_VERSION.tar.gz"
  mkdir -p "$src_dir"
  tar -xzf "$vendor/dl/libghostty-vt-$VT_VERSION.tar.gz" -C "$src_dir" --strip-components=1
fi

prefix="$vendor/prefix"
if [ ! -f "$prefix/lib/pkgconfig/libghostty-vt-static.pc" ] || [ "${FORCE:-}" = 1 ]; then
  # The baseline CPU of the architecture, not this machine's CPU: the library
  # goes into packages that run on other machines.
  # The build asks Git for a version. The ceiling keeps Git out of this
  # repository, whose release tags the build takes for Ghostty's and rejects.
  (cd "$src_dir" && GIT_CEILING_DIRECTORIES="$vendor" "$zig_dir/zig" build -Doptimize=ReleaseFast -Dcpu=baseline --prefix "$prefix")
fi

echo "libghostty-vt $VT_VERSION installed in $prefix"
