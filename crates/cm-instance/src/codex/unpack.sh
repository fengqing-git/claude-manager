if [ "$(cat "$work"/piece-???? | sha256sum | cut -d ' ' -f 1)" != "$sum" ]; then
    rm -rf "$work"
    fail "$name does not have the expected SHA-256; the download was deleted"
fi

echo unpacking
mkdir "$unpack"
# Each part of the pipe says that it got through; the last one reads what tar leaves unread.
{
    { cat "$work"/piece-???? && echo done >&3; } |
        { "$unpacker" -dc && echo done >&3; } |
        { tar -xf - -C "$unpack" --no-same-owner && cat >/dev/null && echo done >&3; }
} 3>"$work/unpacked"
if [ "$(grep -c done "$work/unpacked" 2>/dev/null)" != 3 ] ||
    ! chmod -R u+rwX,go+rX,go-w,ug-s "$unpack"; then
    rm -rf "$unpack"
    need_room
    fail "cannot unpack $name"
fi
found=$(tr -d ' \t\r\n' <"$unpack/codex-package.json" |
    sed -n 's/.*[{,]"version":"\([^"]*\)".*/\1/p')
[ "$found" = "$version" ] || fail "$name holds Codex ${found:-of an unknown version}, not $version"
{ [ -f "$unpack/bin/codex" ] && [ -x "$unpack/bin/codex" ]; } ||
    fail "$name has no bin/codex to run"

# On the disk before it gets its name: a power cut must not leave empty files behind that name.
sync -f "$unpack" || fail "cannot write Codex $version to the disk"
rm -rf "${opt:?}/${version:?}"
mv -T "$unpack" "$opt/$version" || fail "cannot put Codex $version in place"
settle
