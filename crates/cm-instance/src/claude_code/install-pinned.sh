# Installs exactly Claude Code $want, as the user (docs/instance.md, "Claude Code 的版本").
# The official installer's steps (https://claude.ai/install.sh) with the version fixed: the build
# of $want itself is fetched, checked against its release manifest and installed with its own
# `claude install`, so there is one download, without Claude Code's own download deadline.
# A build of $want the native install kept (~/.local/share/claude/versions) is linked again
# instead, as Claude Code's documentation restores its launcher; `claude install` of a version
# kept there says it installed it but leaves the launcher on the other one.
# A download cut short is continued by the next attempt; other releases' files go.
# Exit 79: no such release (the server has none, and it is newer than the latest).
base=https://downloads.claude.ai/claude-code-releases
kept="$HOME/.local/share/claude/versions/$want"
get() {
    curl --proto =https --proto-redir =https -fsSL "$@"
}
runs() {
    case "$(timeout 30 "$HOME/.local/bin/claude" --version 2>/dev/null | head -n 1)" in
    "$want" | "$want "*) return 0 ;;
    esac
    return 1
}
is_newer() {
    awk -v a="$1" -v b="$2" 'BEGIN {
        if (a !~ /^[0-9]+\.[0-9]+\.[0-9]+$/ || b !~ /^[0-9]+\.[0-9]+\.[0-9]+$/) exit 1
        split(a, x, "."); split(b, y, ".")
        for (i = 1; i <= 3; i++) if (x[i] + 0 != y[i] + 0) exit (x[i] + 0 > y[i] + 0) ? 0 : 1
        exit 1
    }'
}
current=$(timeout 30 "$HOME/.local/bin/claude" --version 2>/dev/null | head -n 1)
if runs; then
    echo "Claude Code $want is already installed"
    exit 0
fi
status=$(curl --proto =https --proto-redir =https -sS -o /dev/null -w '%{http_code}' --max-time 60 \
    "$base/$want/manifest.json" 2>/dev/null) || status=
if [ "$status" = 404 ]; then
    # Only a release newer than the one the server calls the latest is taken for missing.
    latest=$(get --max-time 60 "$base/latest" 2>/dev/null) || latest=
    if is_newer "$want" "$latest"; then
        echo "Claude Code $want has not been released; the latest is $latest" >&2
        exit 79
    fi
    echo "The download server has no Claude Code $want (the latest: ${latest:-unknown})" >&2
    exit 1
fi
case "$(uname -m)" in
x86_64 | amd64) platform=linux-x64 ;;
aarch64 | arm64) platform=linux-arm64 ;;
*)
    echo "Claude Code has no build for $(uname -m)" >&2
    exit 1
    ;;
esac
if [ -f /lib/libc.musl-x86_64.so.1 ] || [ -f /lib/libc.musl-aarch64.so.1 ] ||
    ldd /bin/ls 2>&1 | grep -q musl; then
    platform="$platform-musl"
fi
checksum_of() {
    printf '%s' "$1" | tr -d ' \t\r\n' |
        sed -n "s/.*\"$platform\":{[^{}]*\"checksum\":\"\([0-9a-f]\{64\}\)\".*/\1/p"
}
size_of() {
    printf '%s' "$1" | tr -d ' \t\r\n' |
        sed -n "s/.*\"$platform\":{[^{}]*\"size\":\([0-9][0-9]*\).*/\1/p"
}
is_intact() {
    [ -f "$2" ] && printf '%s  %s\n' "$1" "$2" | sha256sum -c --status -
}
link_kept() {
    is_intact "$checksum" "$kept" || return 1
    mkdir -p "$HOME/.local/bin" && ln -sfn "$kept" "$HOME/.local/bin/claude" && runs
}
# fetch URL FILE CHECKSUM SIZE: continues a partial FILE, which stays for the next attempt when
# the download stops; a whole file that does not match is removed.
fetch() {
    if is_intact "$3" "$2"; then
        return 0
    fi
    if [ -n "$4" ] && [ -f "$2" ] && [ "$(($(wc -c <"$2")))" -ge "$4" ]; then
        rm -f -- "$2"
    fi
    if ! get -C - -o "$2" "$1"; then
        echo "Downloading $1 stopped; the next attempt continues it" >&2
        return 1
    fi
    is_intact "$3" "$2" && return 0
    rm -f -- "$2"
    echo "${2##*/} does not match the manifest of Claude Code $want" >&2
    return 1
}
manifest=$(get --max-time 60 "$base/$want/manifest.json") || {
    echo "Cannot read the manifest of Claude Code $want" >&2
    exit 1
}
checksum=$(checksum_of "$manifest")
size=$(size_of "$manifest")
if [ -z "$checksum" ]; then
    echo "Claude Code $want has no build for $platform" >&2
    exit 1
fi
if [ -n "$current" ]; then
    echo "Switching Claude Code from ${current%% *} to $want"
else
    echo "Installing Claude Code $want"
fi
if link_kept; then
    echo "Using Claude Code $want, which was installed before"
    exit 0
fi
dir="$HOME/.claude/downloads"
file="$dir/claude-$want-$platform"
mkdir -p "$dir"
for stale in "$dir"/claude-*-linux-*; do
    case "$stale" in
    "$file" | "$file.zst") ;;
    *) rm -f -- "$stale" ;;
    esac
done
trap 'rm -f -- "$file.unpacked"' EXIT
trap 'exit 129' HUP
trap 'exit 143' TERM
packed=
packed_size=
if command -v zstd >/dev/null 2>&1 && [ -n "$size" ] && ! is_intact "$checksum" "$file"; then
    packed_manifest=$(get --max-time 60 "$base/$want/manifest.zst.json" 2>/dev/null) || packed_manifest=
    packed=$(checksum_of "$packed_manifest")
    packed_size=$(size_of "$packed_manifest")
fi
if [ -n "$packed" ]; then
    fetch "$base/$want/$platform/claude.zst" "$file.zst" "$packed" "$packed_size" || exit 1
    zstd -d -q -c "$file.zst" | head -c "$size" >"$file.unpacked" && mv -f "$file.unpacked" "$file"
    rm -f -- "$file.zst"
    if ! is_intact "$checksum" "$file"; then
        rm -f -- "$file"
        echo "Claude Code $want did not unpack to its manifest's build" >&2
        exit 1
    fi
else
    fetch "$base/$want/$platform/claude" "$file" "$checksum" "$size" || exit 1
fi
chmod +x "$file"
(cd "$dir" && "$file" install "$want" </dev/null)
status=$?
if [ "$status" != 0 ]; then
    # The checked build stays for the next attempt.
    exit "$status"
fi
rm -f -- "$file"
if runs || link_kept; then
    exit 0
fi
echo "claude install $want left another version in place" >&2
exit 1
