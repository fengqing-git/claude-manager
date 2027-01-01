
if [ "$(cat "$work"/piece-???? | sha512sum | cut -d ' ' -f 1)" != "$sum" ]; then
    rm -rf "$work"
    fail "$name does not have the expected SHA-512; the download was deleted"
fi

echo unpacking
mkdir "$unpack"
# The package holds one file. Each part of the pipe says that it got through; the last one reads
# what tar leaves unread.
{
    { cat "$work"/piece-???? && echo done >&3; } |
        { gzip -dc && echo done >&3; } |
        { tar -xf - -C "$unpack" --no-same-owner antigravity && cat >/dev/null && echo done >&3; }
} 3>"$work/unpacked"
if [ "$(grep -c done "$work/unpacked" 2>/dev/null)" != 3 ]; then
    rm -rf "$unpack"
    need_room
    fail "cannot unpack $name"
fi
{ [ ! -L "$unpack/antigravity" ] && [ -s "$unpack/antigravity" ] &&
    mv "$unpack/antigravity" "$unpack/agy" && chmod 0755 "$unpack/agy"; } ||
    fail "$name has no program to run"

# On the disk before it gets its name: a power cut must not leave empty files behind that name.
sync -f "$unpack" || fail "cannot write agy $version to the disk"
rm -rf "${opt:?}/${version:?}"
mv -T "$unpack" "$opt/$version" || fail "cannot put agy $version in place"
settle
