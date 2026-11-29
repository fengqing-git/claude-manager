#!/usr/bin/env bash
# Builds the QEMU pinned in qemu-lock.json into <target>/qemu/<version>: aarch64 on HVF only, no
# TCG, only the devices in qemu-devices.mak, glib linked statically so nothing outside macOS is
# needed at run time. Sources are fetched by commit, so what gets built is exactly what the lock
# names, plus the changes in qemu-patches/, which travel with the licenses. Rebuilds only when
# the inputs change.
# Usage: build-qemu.sh <target folder>
set -euo pipefail

target="${1:?usage: build-qemu.sh <target folder>}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
lock="$root/scripts/macos/qemu-lock.json"
devices="$root/scripts/macos/qemu-devices.mak"
patches="$root/scripts/macos/qemu-patches"
check="$root/scripts/macos/check-macos-binary.py"

# Built for the oldest macOS the app runs on (its LSMinimumSystemVersion), not the build Mac's.
macos_min="$(python3 -I -c 'import json, sys
print(json.load(open(sys.argv[1]))["bundle"]["macOS"]["minimumSystemVersion"])' \
  "$root/apps/desktop/src-tauri/tauri.conf.json")"
export MACOSX_DEPLOYMENT_TARGET="$macos_min"
# Meson's has_function ignores availability, so it finds these on a newer SDK even when the
# minimum macOS lacks them; the build would then call them there and crash. Added in macOS 27.0.
newer_functions=(pipe2 dup3)

# Removes the given configure results from a generated config header, as if the checks had failed.
drop_newer_functions() { # <config header> <macro prefix>
  local name macro
  for name in "${newer_functions[@]}"; do
    macro="$2$(tr '[:lower:]' '[:upper:]' <<<"$name")"
    sed -i '' -E "/^#define $macro( 1)?\$/d" "$1"
    if grep -qE "^#define $macro( |$)" "$1"; then
      echo "could not turn off $macro in $1" >&2
      exit 1
    fi
  done
}

value() {
  python3 -I -c 'import json,sys
data = json.load(open(sys.argv[1]))
for key in sys.argv[2].split("."):
    data = data[key]
print(" ".join(data) if isinstance(data, list) else data)' "$lock" "$1"
}

version="$(value qemu.version)"
output="$target/qemu/$version"
work="$target/qemu-build/$version"
stamp="$({ cat "$lock" "$devices" "$patches"/*.patch "$0" "$check"; echo "$macos_min"; } | shasum -a 256 | cut -d' ' -f1)"
if [[ "$(cat "$output/.complete" 2>/dev/null || true)" == "$stamp" ]]; then
  echo "QEMU $version is up to date in $output"
  exit 0
fi

fetch() { # <git url> <commit> <folder>
  if [[ "$(git -C "$3" rev-parse HEAD 2>/dev/null || true)" != "$2" ]]; then
    rm -rf "$3"
    mkdir -p "$3"
    git -C "$3" init --quiet
    git -C "$3" remote add origin "$1"
    git -C "$3" fetch --quiet --depth 1 origin "$2"
    git -C "$3" checkout --quiet FETCH_HEAD
  fi
  [[ "$(git -C "$3" rev-parse HEAD)" == "$2" ]] || { echo "wrong commit in $3" >&2; exit 1; }
}

mkdir -p "$work"
python3 -m venv "$work/tools"
# shellcheck disable=SC2046 # one argument per pinned tool
"$work/tools/bin/pip" install --quiet --disable-pip-version-check $(value tools)
export PATH="$work/tools/bin:$PATH"

fetch "$(value glib.git)" "$(value glib.commit)" "$work/glib"
# glib keeps gvdb as a submodule, pinned by its own commit.
git -C "$work/glib" submodule update --quiet --init --depth 1 subprojects/gvdb
fetch "$(value qemu.git)" "$(value qemu.commit)" "$work/qemu"

prefix="$work/prefix"
if [[ ! -f "$prefix/lib/pkgconfig/glib-2.0.pc" ||
  "$(cat "$prefix/.macos-min" 2>/dev/null || true)" != "$macos_min" ]]; then
  rm -rf "$work/glib-build" "$prefix"
  meson setup "$work/glib-build" "$work/glib" --prefix="$prefix" --libdir=lib \
    --buildtype=release --default-library=static --wrap-mode=default \
    --force-fallback-for=pcre2,libffi,gvdb \
    -Dc_args=-Werror=unguarded-availability-new \
    -Dtests=false -Dintrospection=disabled -Dman-pages=disabled -Ddocumentation=false \
    -Dnls=disabled -Dlibmount=disabled -Dselinux=disabled -Dxattr=false \
    -Ddtrace=disabled -Dsystemtap=disabled -Dsysprof=disabled -Dglib_debug=disabled \
    -Doss_fuzz=disabled
  drop_newer_functions "$work/glib-build/config.h" HAVE_
  meson install -C "$work/glib-build" --quiet
  echo "$macos_min" > "$prefix/.macos-min"
fi

# QEMU only asks pkg-config for the public libraries, which is too few for static ones.
mkdir -p "$work/bin"
cat > "$work/bin/pkg-config" <<EOF
#!/bin/sh
exec "$work/tools/bin/pkgconf" --static "\$@"
EOF
chmod +x "$work/bin/pkg-config"

git -C "$work/qemu" checkout --quiet --force HEAD
git -C "$work/qemu" clean --quiet -fdx
for patch in "$patches"/*.patch; do
  patch --quiet -d "$work/qemu" -p1 < "$patch"
done
cp "$devices" "$work/qemu/configs/devices/aarch64-softmmu/cm.mak"
rm -rf "$work/qemu-build"
mkdir -p "$work/qemu-build"
(
  cd "$work/qemu-build"
  PKG_CONFIG="$work/bin/pkg-config" PKG_CONFIG_PATH="$prefix/lib/pkgconfig" \
    ../qemu/configure --target-list=aarch64-softmmu \
    --without-default-features --without-default-devices --with-devices-aarch64=cm \
    --enable-hvf --disable-tcg --enable-vhost-user --enable-fdt=internal \
    --disable-docs --disable-guest-agent --disable-tools --enable-trace-backends=nop \
    --extra-cflags=-Werror=unguarded-availability-new \
    --enable-strip --prefix="$work/qemu-install"
  drop_newer_functions "$work/qemu-build/config-host.h" CONFIG_
  ninja qemu-system-aarch64
)

program="$work/qemu-build/qemu-system-aarch64"
python3 -I "$check" binary "$program" "$macos_min"
foreign="$(otool -L "$program" | tail -n +2 | awk '{print $1}' | grep -vE '^(/usr/lib/|/System/Library/)' || true)"
if [[ -n "$foreign" ]]; then
  echo "QEMU links libraries that macOS does not provide:" >&2
  echo "$foreign" >&2
  exit 1
fi

rm -rf "$output"
mkdir -p "$output/share" "$output/licenses"
install -m 0755 "$program" "$output/qemu-system-aarch64"
bunzip2 -c "$work/qemu/pc-bios/edk2-aarch64-code.fd.bz2" > "$output/share/edk2-aarch64-code.fd"
bunzip2 -c "$work/qemu/pc-bios/edk2-arm-vars.fd.bz2" > "$output/share/edk2-arm-vars.fd"
cp "$work/qemu/COPYING" "$work/qemu/COPYING.LIB" "$output/licenses/"
cp "$work/qemu/pc-bios/edk2-licenses.txt" "$output/licenses/"
mkdir -p "$output/licenses/glib" "$output/licenses/patches"
cp "$work/glib/COPYING" "$output/licenses/glib/"
cp "$patches"/*.patch "$output/licenses/patches/"
{
  echo "QEMU $version: $(value qemu.git) at $(value qemu.commit)"
  echo "glib $(value glib.version), unmodified: $(value glib.git) at $(value glib.commit)"
  echo "QEMU is modified by the files in patches/ and built with the device list below."
  echo
  cat "$devices"
} > "$output/licenses/SOURCE.txt"
# codesign refuses extended attributes, which some folders add to every new file.
xattr -c "$output/qemu-system-aarch64"
codesign --force --sign - --entitlements "$root/macos/qemu.entitlements" "$output/qemu-system-aarch64"
echo "$stamp" > "$output/.complete"
ls -l "$output/qemu-system-aarch64"
"$output/qemu-system-aarch64" -version | head -1
