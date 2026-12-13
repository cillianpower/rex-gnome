#!/bin/sh
# Installs rex-gnome.
#
#   curl -fsSL https://grikomsn.github.io/rex-gnome/install.sh | sh
#
# On Debian 13+, Ubuntu 25.04+, Fedora 42+, and Alpine 3.22+ it adds the
# rex-gnome package repository and installs the package, so the system's
# updates keep it current. On Arch it installs the release's package. On
# other systems, or with --method tarball, it installs the release tarball
# into ~/.local without root.
#
# Options:
#   --method auto|repo|tarball   How to install. The default is auto.
#   --version X.Y.Z              A release other than the latest (tarball and
#                                Arch only).
#   --uninstall                  Remove what --method tarball installed.
#   --help                       Show this text.
set -eu

REPO=grikomsn/rex-gnome
# Both can point to a mirror, or to a local copy for testing.
PAGES=${REX_GNOME_PAGES:-https://grikomsn.github.io/rex-gnome}
RELEASES=${REX_GNOME_RELEASES:-https://github.com/$REPO/releases}
ID_DESKTOP=io.github.grikomsn.RexGnome
REX_DOCS=https://www.superlogical.com/rex/docs/linux/installation

method=auto
version=latest
uninstall=0

say() { printf '%s\n' "$*"; }
usage() {
  cat <<'EOF'
Installs rex-gnome.

  curl -fsSL https://grikomsn.github.io/rex-gnome/install.sh | sh
  curl -fsSL https://grikomsn.github.io/rex-gnome/install.sh | sh -s -- --method tarball

Options:
  --method auto|repo|tarball   How to install. The default is auto: the
                               package repository on Debian 13+, Ubuntu
                               25.04+, Fedora 42+, and Alpine 3.22+, the
                               release package on Arch, and the tarball in
                               ~/.local on other systems.
  --version X.Y.Z              A release other than the latest (tarball
                               and Arch only).
  --uninstall                  Remove what --method tarball installed.
  --help                       Show this text.
EOF
}
fail() {
  printf 'install.sh: %s\n' "$*" >&2
  exit 1
}

while [ $# -gt 0 ]; do
  case $1 in
    --method) method=${2:?--method needs a value}; shift 2 ;;
    --method=*) method=${1#*=}; shift ;;
    --version) version=${2:?--version needs a value}; shift 2 ;;
    --version=*) version=${1#*=}; shift ;;
    --uninstall) uninstall=1; shift ;;
    --help | -h) usage; exit 0 ;;
    *) fail "unknown option $1. See --help." ;;
  esac
done
case $method in auto | repo | tarball) ;; *) fail "--method is auto, repo, or tarball" ;; esac

# Where the tarball method puts files.
bin_dir=$HOME/.local/bin
data_dir=${XDG_DATA_HOME:-$HOME/.local/share}
tarball_files="$bin_dir/rex-gnome
$data_dir/applications/$ID_DESKTOP.desktop
$data_dir/metainfo/$ID_DESKTOP.metainfo.xml
$data_dir/icons/hicolor/scalable/apps/$ID_DESKTOP.svg"

if [ "$uninstall" = 1 ]; then
  say "$tarball_files" | while IFS= read -r file; do
    if [ -e "$file" ]; then
      rm -f "$file"
      say "Removed $file"
    fi
  done
  say "A package from a repository is removed with the system's package manager."
  exit 0
fi

[ "$(uname -s)" = Linux ] || fail "rex-gnome runs on Linux only."
[ "$(uname -m)" = x86_64 ] || fail "there are builds for x86_64 only. To build it yourself, see https://github.com/$REPO#build"

# fetch URL FILE
fetch() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --retry 3 -o "$2" "$1"
  elif command -v wget >/dev/null 2>&1; then
    wget -q -O "$2" "$1"
  else
    fail "curl or wget is needed."
  fi
}

# as_root COMMAND...
as_root() {
  if [ "$(id -u)" = 0 ]; then
    "$@"
  elif command -v sudo >/dev/null 2>&1; then
    sudo "$@"
  elif command -v doas >/dev/null 2>&1; then
    doas "$@"
  else
    fail "this needs root, and there is no sudo or doas. Run it as root, or use --method tarball."
  fi
}

# at_least VERSION MINIMUM: true when VERSION >= MINIMUM, by number.
at_least() {
  awk -v a="$1" -v b="$2" 'BEGIN {
    n = split(a, x, "."); m = split(b, y, ".")
    for (i = 1; i <= (n > m ? n : m); i++) {
      if (x[i] + 0 > y[i] + 0) exit 0
      if (x[i] + 0 < y[i] + 0) exit 1
    }
    exit 0
  }'
}

# The release's version number, such as 0.1.0.
release_version() {
  if [ "$version" != latest ]; then
    say "${version#v}"
    return
  fi
  # The latest release's page redirects to its tag.
  if command -v curl >/dev/null 2>&1; then
    headers=$(curl -fsSI "$RELEASES/latest" 2>/dev/null || true)
  else
    headers=$(wget -q -S --spider --max-redirect=0 "$RELEASES/latest" 2>&1 || true)
  fi
  location=$(say "$headers" | tr -d '\r' | sed -n 's/^ *[Ll]ocation: .*\/tag\/v//p' | tail -1)
  [ -n "$location" ] || fail "could not find the latest release at $RELEASES."
  say "$location"
}

# Which repository the system can use: apt, dnf, apk, arch, or none.
os_id=
os_version=
os_like=
if [ -r /etc/os-release ]; then
  # shellcheck disable=SC1091
  . /etc/os-release
  os_id=${ID:-}
  os_version=${VERSION_ID:-0}
  os_like=${ID_LIKE:-}
fi
family=none
case $os_id in
  debian) at_least "$os_version" 13 && family=apt ;;
  ubuntu) at_least "$os_version" 25.04 && family=apt ;;
  fedora) at_least "$os_version" 42 && family=dnf ;;
  alpine) at_least "$os_version" 3.22 && family=apk ;;
  arch | archarm | endeavouros | manjaro | cachyos) family=arch ;;
  *)
    case " $os_like " in
      *" arch "*) family=arch ;;
    esac
    ;;
esac
libc=gnu
[ "$os_id" = alpine ] && libc=musl

if [ "$method" = repo ] && [ "$family" = none ]; then
  fail "there is no rex-gnome repository for ${os_id:-this system} ${os_version}. Use --method tarball."
fi
if [ "$method" = auto ]; then
  if [ "$family" = none ]; then method=tarball; else method=repo; fi
fi

install_apt() {
  as_root mkdir -p /etc/apt/keyrings
  fetch "$PAGES/rex-gnome-packages.asc" "$tmp/key.asc"
  as_root cp "$tmp/key.asc" /etc/apt/keyrings/rex-gnome.asc
  as_root chmod 644 /etc/apt/keyrings/rex-gnome.asc
  cat >"$tmp/rex-gnome.sources" <<EOF
Types: deb
URIs: $PAGES/apt/
Suites: ./
Signed-By: /etc/apt/keyrings/rex-gnome.asc
EOF
  as_root cp "$tmp/rex-gnome.sources" /etc/apt/sources.list.d/rex-gnome.sources
  as_root apt-get update
  as_root apt-get install -y rex-gnome
}

install_dnf() {
  cat >"$tmp/rex-gnome.repo" <<EOF
[rex-gnome]
name=rex-gnome
baseurl=$PAGES/rpm/
enabled=1
gpgcheck=1
repo_gpgcheck=1
gpgkey=$PAGES/rex-gnome-packages.asc
EOF
  as_root cp "$tmp/rex-gnome.repo" /etc/yum.repos.d/rex-gnome.repo
  as_root dnf install -y rex-gnome
}

install_apk() {
  fetch "$PAGES/rex-gnome.rsa.pub" "$tmp/rex-gnome.rsa.pub"
  as_root cp "$tmp/rex-gnome.rsa.pub" /etc/apk/keys/rex-gnome.rsa.pub
  if ! grep -qx "$PAGES/apk" /etc/apk/repositories; then
    say "$PAGES/apk" | as_root tee -a /etc/apk/repositories >/dev/null
  fi
  as_root apk update
  as_root apk add rex-gnome
}

install_arch() {
  number=$(release_version)
  file="rex-gnome-$number-1-x86_64.pkg.tar.zst"
  fetch "$RELEASES/download/v$number/$file" "$tmp/$file"
  fetch "$RELEASES/download/v$number/SHA256SUMS" "$tmp/SHA256SUMS"
  (cd "$tmp" && grep " $file\$" SHA256SUMS | sha256sum -c -) || fail "the download does not match its checksum."
  as_root pacman -U --noconfirm "$tmp/$file"
}

install_tarball() {
  number=$(release_version)
  name="rex-gnome-$number-x86_64-linux-$libc"
  fetch "$RELEASES/download/v$number/$name.tar.gz" "$tmp/$name.tar.gz"
  fetch "$RELEASES/download/v$number/SHA256SUMS" "$tmp/SHA256SUMS"
  (cd "$tmp" && grep " $name.tar.gz\$" SHA256SUMS | sha256sum -c -) || fail "the download does not match its checksum."
  tar -xzf "$tmp/$name.tar.gz" -C "$tmp"
  src=$tmp/$name
  mkdir -p "$bin_dir" "$data_dir/applications" "$data_dir/metainfo" "$data_dir/icons/hicolor/scalable/apps"
  cp "$src/bin/rex-gnome" "$bin_dir/rex-gnome"
  chmod 755 "$bin_dir/rex-gnome"
  # The launcher names the binary by its full path, whatever PATH the
  # desktop has.
  sed "s|^Exec=rex-gnome|Exec=$bin_dir/rex-gnome|" "$src/share/applications/$ID_DESKTOP.desktop" \
    >"$data_dir/applications/$ID_DESKTOP.desktop"
  cp "$src/share/metainfo/$ID_DESKTOP.metainfo.xml" "$data_dir/metainfo/"
  cp "$src/share/icons/hicolor/scalable/apps/$ID_DESKTOP.svg" "$data_dir/icons/hicolor/scalable/apps/"
  update-desktop-database "$data_dir/applications" >/dev/null 2>&1 || true
  gtk-update-icon-cache -q -t "$data_dir/icons/hicolor" >/dev/null 2>&1 || true
  say "Installed:"
  say "$tarball_files" | sed 's/^/  /'
  case ":$PATH:" in
    *":$bin_dir:"*) ;;
    *) say "Add $bin_dir to PATH to run rex-gnome from a terminal." ;;
  esac
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

if [ "$method" = repo ]; then
  say "Installing rex-gnome from the $family repository."
  "install_$family"
  binary=$(command -v rex-gnome || say /usr/bin/rex-gnome)
else
  say "Installing rex-gnome into ~/.local."
  install_tarball
  binary=$bin_dir/rex-gnome
fi

# The binary refuses to start when the system's GTK or libadwaita is too old.
if ! installed=$("$binary" --version 2>&1); then
  say "$installed" >&2
  fail "rex-gnome is installed but does not start. It needs GTK 4.18 and libadwaita 1.7 or later."
fi
say "$installed is ready. Open it from the app grid, or run rex-gnome."

if ! command -v rex >/dev/null 2>&1; then
  say ""
  say "rex-gnome needs a Rex server, which this script does not install."
  say "Install Rex from $REX_DOCS"
fi
