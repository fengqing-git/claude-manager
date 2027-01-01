"""Signing in with Google by the protocol: it opens a browser by itself and tells us no address.

Relied on by nothing: it is why the app signs in with `agy login` instead."""
from bed.client import Agy, until
from bed.scene import HOME, OUT, SETTINGS, Scene, write
import os

s = Scene("loginacp")
os.remove(SETTINGS)
got = f"{OUT}/loginacp_browser"
write(f"{HOME}/browser.sh", f'#!/bin/sh\necho "$@" >>{got}\n')
os.chmod(f"{HOME}/browser.sh", 0o755)
a = s.app(env={"GEMINI_API_KEY": "", "BROWSER": f"{HOME}/browser.sh"})
assert isinstance(a, Agy)
asked = a.begin("authenticate", {"methodId": "oauth-personal"})
until(lambda: a.end_of(asked, 0.1) or os.path.exists(got), 5)
s.same("no message has an address", [m for m in a.seen if "accounts.google.com" in str(m)], [])
s.show("its answer", a.end_of(asked, 0.1))
s.end()
