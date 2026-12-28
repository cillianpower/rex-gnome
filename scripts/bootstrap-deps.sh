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
# The packages that the build of libghostty-vt uses: the checksum, the name of
# the file, and the hash that build.zig.zon has for it. Change them with
# VT_VERSION.
VT_PACKAGES="
cbe70387fdec7ba9bdaea4c28f1ea4a09a771eec03fd8165bff1f9ae9f604daa aro-d0c8c4d9c55daa7ef6e40cf0f630a5b5e900989b aro-0.0.0-JSD1QtuBNwCASyBtNF3pqTl_W3oAJQGEVyFAtrBSE_Pa
87d4f8893ef4e08f224973608ffebf94268a81380ba79c12e8841968c80aa212 highway-66486a10623fa0d72fe91260f96c892e41aceb06 N-V-__8AAGmZhABbsPJLfbqrh6JTHsXhY6qCaLAQyx25e0XE
e344433bcce14759529e58ea600e67d7c39846b1775b122f88db7cb4dad58591 translate_c-02ff0c523fb92a38939b04d0145c4a9602a74d56 translate_c-2.0.0-Q_BUWltOBwBYABF84EUL208pIFeUIwbBs29FmVBaafN5
9e574f5b72c07f426eb31e2604860f22ba0fc5f9ccb44ef44e3212a5e9001828 uucode-1fb73433bba5d93366c57f23ff2e9d7939746500 uucode-0.2.0-ZZjBPm6FVgBcY-79AHV8ckQj86z0JwOyVyj89VeZrEiv
17877d346f7988651d6c62e45b2e3b05c86809a6442c5e34612374b2a9719a1c wuffs-7411f488fe2e2c205c3d3b3d28638b7356522930 N-V-__8AAP5JWgCGP_AD0teWpa4krRvE9VPZzvviGdbmN4jI
"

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
    curl -fsSL --retry 5 --retry-all-errors --connect-timeout 20 -o "$dest" "$url"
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
  # Zig 0.17.1 crashes when one of its own downloads stalls. So curl gets the
  # packages, and they go where the build looks before it downloads.
  while read -r sha name hash; do
    [ -n "$name" ] || continue
    fetch "https://deps.files.ghostty.org/$name.tar.gz" "$sha" "$vendor/dl/$name.tar.gz"
    mkdir -p "$src_dir/zig-pkg/$hash"
    tar -xzf "$vendor/dl/$name.tar.gz" -C "$src_dir/zig-pkg/$hash" --strip-components=1
  done <<<"$VT_PACKAGES"
  # The baseline CPU of the architecture, not this machine's CPU: the library
  # goes into packages that run on other machines.
  # The build asks Git for a version. The ceiling keeps Git out of this
  # repository, whose release tags the build takes for Ghostty's and rejects.
  (cd "$src_dir" && GIT_CEILING_DIRECTORIES="$vendor" "$zig_dir/zig" build -Doptimize=ReleaseFast -Dcpu=baseline --prefix "$prefix")
fi

echo "libghostty-vt $VT_VERSION installed in $prefix"
