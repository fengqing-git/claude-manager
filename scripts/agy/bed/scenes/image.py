"""Pictures: they reach the model, one that is none is refused before, and the history has them no more.

Relied on by the relay, which keeps a copy of each."""
import base64
import struct
import zlib

from bed.scene import Scene


def png(size=4):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    head = struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)
    rows = b"".join(b"\0" + b"\xff\0\0" * size for _ in range(size))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def block(data):
    return {"type": "image", "mimeType": "image/png", "data": base64.b64encode(data).decode()}


s = Scene("image")
a = s.app()
talk, _ = s.open(a)
look = {"type": "text", "text": "look"}
_, end = s.say(a, talk, [look, block(png())])
s.same("a picture goes with the words", end["stopReason"], "end_turn")
parts = s.model.talks()[-1]["contents"][-1]["parts"]
s.same("as it is", [part["inlineData"]["data"] for part in parts if "inlineData" in part], [block(png())["data"]])
_, end = s.say(a, talk, [look, block(b"not a picture")])
s.same("one that is none is refused", end["error"]["code"], -32602)
s.show("in these words", end["error"]["message"])
a.close()

b = s.app("b")
since, _ = s.load(b, talk)
s.becomes("the history has the words", lambda: b.said(since, "user_message_chunk"), "look")
s.same("and no picture", [u for u in b.updates(None, since) if (u.get("content") or {}) and "image" in str(u["content"])], [])
s.end()
