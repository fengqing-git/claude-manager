# One connection is slow, and some stand still: small pieces, several at once. Each is appended
# to, so curl must not try again by itself: it would add what is there already.
fetch_piece='
file=$work/piece-$(printf %04d "$1")
from=$(($1 * piece))
size=$((bytes - from))
[ "$size" -le "$piece" ] || size=$piece
length() {
    if [ -f "$1" ]; then echo $(($(wc -c <"$1"))); else echo 0; fi
}
finish() {
    rm -f "$file.pid" "$file.said"
}
halt() {
    kill "$!"
    wait "$!"
    exit 1
}
give_up() {
    echo "$1" >"$file.said"
    mv -f "$file.said" "$work/stop"
    exit 1
}
trap finish EXIT
trap halt TERM
echo "$$" >"$file.pid"
# After a power cut a file may have its new name but not all of its content.
if [ -f "$file" ] && [ "$(length "$file")" -ne "$size" ]; then
    mv -f "$file" "$file.part"
fi
failures=0
while [ ! -e "$work/stop" ] && [ ! -f "$file" ]; do
    had=$(length "$file.part")
    code=0
    if [ "$had" -lt "$size" ]; then
        # More than was asked for can only be the whole package, sent from its start.
        curl --proto "$protocols" --proto-redir "$protocols" -fsSL --connect-timeout 30 \
            --speed-limit 1000 --speed-time 30 --max-filesize "$((size - had))" \
            -r "$((from + had))-$((from + size - 1))" "$url" >>"$file.part" 2>"$file.said" &
        wait "$!"
        code=$?
    fi
    has=$(length "$file.part")
    if [ "$code" -eq 63 ] || [ "$has" -gt "$size" ]; then
        rm -f "$file.part"
        give_up "the server sends the whole package when it is asked for a part"
    fi
    if [ "$has" -eq "$size" ]; then
        mv -f "$file.part" "$file" || give_up "cannot rename $file.part"
        continue
    fi
    if [ "$code" -eq 0 ]; then
        # All of the answer, and too short for the piece: a page of somebody on the way.
        rm -f "$file.part"
        give_up "the server sends something else than the package"
    fi
    [ "$has" -eq "$had" ] || failures=0
    failures=$((failures + 1))
    if [ "$failures" -ge 5 ] || [ "$code" -eq 23 ]; then
        said=$(grep "^curl: (" "$file.said" | tail -n 1)
        give_up "${said:-curl ended with $code}"
    fi
    sleep 3 &
    wait "$!"
done
[ -f "$file" ]
'
url=$downloads/$name
count=$(((bytes + piece - 1) / piece))
export work piece bytes url protocols
tell
is_fetching=yes
seq 0 $((count - 1)) | xargs -P 8 -n 1 sh -c "$fetch_piece" sh >/dev/null 2>&1 &
while kill -0 "$!" 2>/dev/null; do
    sleep 1
    tell
    [ ! -e "$work/stop" ] || halt
done
is_fetching=
tell
if [ "$(ls "$work" | grep -c '^piece-[0-9]*$')" -lt "$count" ]; then
    need_room
    why=$(cat "$work/stop" 2>/dev/null)
    fail "${why:-the download of $name ended early}"
fi

