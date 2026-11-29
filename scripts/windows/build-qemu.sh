#!/usr/bin/env bash
# Cross-builds the Windows QEMU pinned in qemu-build-lock.json into <target>/qemu-windows/<version>:
# qemu-system-x86_64.exe on WHPX only, no TCG, with glib, pixman and zlib linked statically so it
# needs nothing beyond Windows itself, and named after Claude Manager in its version information and
# icon (patch 0003). package.py puts it in place of the stock program from qemu-source-lock.json, as
# cm-sandbox.exe; the stock package's other files stay. Sources are fetched by commit, so what
# gets built is exactly what the lock names, plus the changes in qemu-patches/, which travel with
# the licenses. Rebuilds only when the inputs change. Needs Homebrew's mingw-w64, in the versions the
# lock names (`brew install mingw-w64`; the script refuses others).
# Usage: build-qemu.sh <target folder>
set -euo pipefail

target="${1:?usage: build-qemu.sh <target folder>}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
lock="$root/scripts/windows/qemu-build-lock.json"
stock="$root/scripts/windows/qemu-source-lock.json"
patches="$root/scripts/windows/qemu-patches"
# Patch 0003's version information shows the app's own icon.
icon="$root/apps/desktop/src-tauri/icons/icon.ico"
host=x86_64-w64-mingw32

command -v "$host-gcc" >/dev/null || { echo "$host-gcc is missing: brew install mingw-w64" >&2; exit 1; }

value() { # <lock> <key>
  python3 -I -c 'import json,sys
data = json.load(open(sys.argv[1]))
for key in sys.argv[2].split("."):
    data = data[key]
print(" ".join(data) if isinstance(data, list) else data)' "$1" "$2"
}

# The cross toolchain on PATH, in the lock's terms.
toolchain() {
  local mingw
  mingw="$(printf '#include <_mingw.h>\n__MINGW64_VERSION_MAJOR.__MINGW64_VERSION_MINOR.__MINGW64_VERSION_BUGFIX\n' |
    "$host-gcc" -E -P -x c - | tail -1 | tr -d ' ')"
  echo "mingw-w64 $mingw gcc $("$host-gcc" -dumpfullversion) binutils $("$host-ld" --version | head -1 | awk '{print $NF}')"
}
expected="mingw-w64 $(value "$lock" toolchain.mingw-w64) gcc $(value "$lock" toolchain.gcc) binutils $(value "$lock" toolchain.binutils)"
if [[ "$(toolchain)" != "$expected" ]]; then
  echo "found $(toolchain), but qemu-build-lock.json asks for $expected" >&2
  exit 1
fi

version="$(value "$lock" qemu.version)"
# The stock package keeps providing everything but the program, so both must be the same release.
if [[ "$(value "$stock" version)" != "$version" ]]; then
  echo "QEMU $version would replace stock QEMU $(value "$stock" version); lock the same version" >&2
  exit 1
fi
output="$target/qemu-windows/$version"
work="$target/qemu-windows-build/$version"
libraries="$({ cat "$lock" "$0"; } | shasum -a 256 | cut -d' ' -f1)"
stamp="$({ echo "$libraries"; cat "$patches"/*.patch "$icon"; } | shasum -a 256 | cut -d' ' -f1)"
if [[ "$(cat "$output/.complete" 2>/dev/null || true)" == "$stamp" ]]; then
  echo "Windows QEMU $version is up to date in $output"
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
"$work/tools/bin/pip" install --quiet --disable-pip-version-check $(value "$lock" tools)
export PATH="$work/tools/bin:$PATH"

for name in zlib glib pixman qemu; do
  fetch "$(value "$lock" "$name.git")" "$(value "$lock" "$name.commit")" "$work/$name"
done
# glib keeps gvdb as a submodule, pinned by its own commit, and names libffi's port by branch only.
git -C "$work/glib" submodule update --quiet --init --depth 1 subprojects/gvdb
fetch "$(value "$lock" libffi.git)" "$(value "$lock" libffi.commit)" "$work/glib/subprojects/libffi"

# Only the libraries built here, never the build Mac's, and always their static form.
prefix="$work/prefix"
mkdir -p "$work/bin"
cat > "$work/bin/pkg-config" <<EOF
#!/bin/sh
PKG_CONFIG_LIBDIR="$prefix/lib/pkgconfig" exec "$work/tools/bin/pkgconf" --static "\$@"
EOF
chmod +x "$work/bin/pkg-config"
cat > "$work/cross.ini" <<EOF
[binaries]
c = '$host-gcc'
cpp = '$host-g++'
ar = '$host-ar'
strip = '$host-strip'
windres = '$host-windres'
pkg-config = '$work/bin/pkg-config'

[host_machine]
system = 'windows'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
EOF

if [[ "$(cat "$prefix/.inputs" 2>/dev/null || true)" != "$libraries" ]]; then
  rm -rf "$prefix" "$work/glib-build" "$work/pixman-build"
  mkdir -p "$prefix/include" "$prefix/lib/pkgconfig"

  git -C "$work/zlib" clean --quiet -fdx
  make -s -C "$work/zlib" -f win32/Makefile.gcc PREFIX="$host-" libz.a
  cp "$work/zlib/zlib.h" "$work/zlib/zconf.h" "$prefix/include/"
  cp "$work/zlib/libz.a" "$prefix/lib/"
  cat > "$prefix/lib/pkgconfig/zlib.pc" <<EOF
prefix=$prefix
Name: zlib
Description: zlib compression library
Version: $(value "$lock" zlib.version)
Libs: -L\${prefix}/lib -lz
Cflags: -I\${prefix}/include
EOF

  meson setup "$work/glib-build" "$work/glib" --cross-file "$work/cross.ini" \
    --prefix="$prefix" --libdir=lib --buildtype=release --default-library=static \
    --wrap-mode=default --force-fallback-for=pcre2,libffi,gvdb,proxy-libintl \
    -Dtests=false -Dintrospection=disabled -Dman-pages=disabled -Ddocumentation=false \
    -Dnls=disabled -Ddtrace=disabled -Dsystemtap=disabled -Dsysprof=disabled \
    -Dglib_debug=disabled -Doss_fuzz=disabled
  meson install -C "$work/glib-build" --quiet

  meson setup "$work/pixman-build" "$work/pixman" --cross-file "$work/cross.ini" \
    --prefix="$prefix" --libdir=lib --buildtype=release --default-library=static \
    -Dtests=disabled -Ddemos=disabled -Dgtk=disabled -Dlibpng=disabled -Dopenmp=disabled
  meson install -C "$work/pixman-build" --quiet
  echo "$libraries" > "$prefix/.inputs"
fi

git -C "$work/qemu" checkout --quiet --force HEAD
git -C "$work/qemu" clean --quiet -fdx
for patch in "$patches"/*.patch; do
  patch --quiet -d "$work/qemu" -p1 < "$patch"
done
cp "$icon" "$work/qemu/pc-bios/claude-manager.ico"
rm -rf "$work/qemu-build"
mkdir -p "$work/qemu-build"
# Upstream turns warnings into errors in git checkouts; the compiler here is Homebrew's, not pinned.
configure_options=(--cross-prefix="$host-" --target-list=x86_64-softmmu --static
  --without-default-features --enable-whpx --disable-tcg --enable-pixman
  --disable-docs --disable-guest-agent --disable-tools --disable-werror)
(
  cd "$work/qemu-build"
  PKG_CONFIG="$work/bin/pkg-config" ../qemu/configure "${configure_options[@]}"
  ninja qemu-system-x86_64.exe
)

program="$work/qemu-build/qemu-system-x86_64.exe"
# Statically linked: only DLLs every supported Windows has. WinHvPlatform.dll is loaded at run time.
system_dlls='^(api-ms-win-[a-z0-9-]+|advapi32|bcrypt|crypt32|dbghelp|dnsapi|gdi32|iphlpapi|kernel32|msvcrt|ntdll|ole32|oleaut32|setupapi|shell32|shlwapi|ucrtbase|user32|userenv|winmm|ws2_32)\.dll$'
foreign="$("$host-objdump" -p "$program" | awk '/DLL Name:/ {print tolower($3)}' |
  grep -vE "$system_dlls" || true)"
if [[ -n "$foreign" ]]; then
  echo "QEMU links DLLs that Windows does not provide:" >&2
  echo "$foreign" >&2
  exit 1
fi
# Task Manager lists the program by the version information patch 0003 sets.
python3 -I -c 'import sys
data = open(sys.argv[1], "rb").read()
for text in ("Claude Manager Sandbox", "cm-sandbox.exe"):
    if text.encode("utf-16-le") not in data:
        sys.exit(f"the QEMU version information lacks {text!r}")
if "QEMU machine emulators".encode("utf-16-le") in data:
    sys.exit("the QEMU version information still describes stock QEMU")' "$program"

rm -rf "$output"
mkdir -p "$output/licenses/patches"
install -m 0644 "$program" "$output/qemu-system-x86_64.exe"
"$host-strip" "$output/qemu-system-x86_64.exe"
cp "$work/qemu/COPYING" "$work/qemu/COPYING.LIB" "$output/licenses/"
copy_license() { # <name> <file>
  mkdir -p "$output/licenses/$1"
  cp "$2" "$output/licenses/$1/"
}
copy_license glib "$work/glib/COPYING"
copy_license pixman "$work/pixman/COPYING"
copy_license zlib "$work/zlib/LICENSE"
for subproject in pcre2 libffi proxy-libintl; do
  folder="$(find "$work/glib/subprojects" -maxdepth 1 -type d -name "$subproject*" ! -name '*.wrap' |
    head -1)"
  license="$(find "$folder" -maxdepth 1 -type f \( -iname 'LICEN[CS]E*' -o -iname 'COPYING*' \) |
    head -1)"
  [[ -n "$license" ]] || { echo "no license file for $subproject" >&2; exit 1; }
  copy_license "$subproject" "$license"
done
cp "$patches"/*.patch "$output/licenses/patches/"
cp "$icon" "$output/licenses/patches/claude-manager.ico"
{
  echo "QEMU $version: $(value "$lock" qemu.git) at $(value "$lock" qemu.commit)"
  for name in glib pixman zlib; do
    echo "$name $(value "$lock" "$name.version"), unmodified: $(value "$lock" "$name.git") at $(value "$lock" "$name.commit")"
  done
  echo "libffi, unmodified: $(value "$lock" libffi.git) at $(value "$lock" libffi.commit)"
  echo "pcre2 and proxy-libintl: the versions glib $(value "$lock" glib.version) pins in subprojects/, unmodified"
  echo "QEMU is modified by the files in patches/ (claude-manager.ico goes to pc-bios/), and"
  echo "configured with:"
  echo "  ${configure_options[*]}"
  echo "Toolchain: Homebrew $expected"
} > "$output/licenses/SOURCE.txt"
echo "$stamp" > "$output/.complete"
ls -l "$output/qemu-system-x86_64.exe"
