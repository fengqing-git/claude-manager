"""Signing in with Google: `agy login` prints the address and waits, for the browser with a screen and for a code
without one. It will not while it goes by a key, unless told to for this once.

Relied on by the account's sign-in, which takes the address from what it prints."""
import os
import re
import subprocess

from bed.client import until
from bed.scene import HOME, OUT, SETTINGS, Scene, read, write

ADDRESS = re.compile(r"https://accounts\.google\.com/\S+")
NO_KEY = ["--settings", '{"modelProvider":""}']


GOT = f"{OUT}/loginurl_browser"


def login(name, *words, env=None, opens=False):
    """What it printed until it had an address, and a browser that one where it `opens` it; and whether it still waits
    then."""
    path = f"{OUT}/loginurl_{name}.txt"
    with open(path, "w") as file:
        program = subprocess.Popen(["agy", *words], stdin=subprocess.PIPE, stdout=file, stderr=file,
                                   env={**os.environ, **(env or {})})
    until(lambda: ADDRESS.search(read(path)) or program.poll() is not None, 15)
    if opens:
        until(lambda: os.path.exists(GOT), 5)
    waits = program.poll() is None
    program.terminate()
    program.wait()
    return read(path), waits


s = Scene("loginurl")
write(SETTINGS, "{}")
write(f"{HOME}/browser.sh", f'#!/bin/sh\necho "$@" >>{GOT}\n')
os.chmod(f"{HOME}/browser.sh", 0o755)
SCREEN = {"DISPLAY": ":0", "BROWSER": f"{HOME}/browser.sh"}
said, waits = login("screen", "login", env=SCREEN, opens=True)
s.same("the browser gets the very address it prints, once", read(GOT).split(), ADDRESS.findall(said))
s.has("with a screen it comes back to this computer", ADDRESS.search(said)[0], "redirect_uri=http%3A%2F%2Flocalhost%3A", "%2Fauth%2Fcallback")
s.check("and waits for that", waits)
said, waits = login("code", "login", "--no-browser", env=SCREEN)
s.has("else the page shows a code", ADDRESS.search(said)[0], "redirect_uri=https%3A%2F%2Fantigravity.google%2Foauth-callback")
s.check("which it waits for", waits and "Paste the authorization code" in said)
s.same("and no browser opens", len(read(GOT).split()), 1)
said, waits = login("noscreen", "login", env={**SCREEN, "DISPLAY": ""})
s.has("nor without a screen, where it goes over to the code by itself", said, "no graphical display available", "Paste the authorization code")
said, waits = login("wayland", "login", env={**SCREEN, "DISPLAY": "", "WAYLAND_DISPLAY": "wayland-0"})
s.show("with a Wayland screen alone", said)

s.step("while it goes by a key")
s.configure()
said, _ = login("key", "login", env={**SCREEN, **s.key})
s.same("there is no address", ADDRESS.findall(said), [])
said, waits = login("once", *NO_KEY, "login", env={**SCREEN, **s.key})
s.check("but there is with other settings for this once", bool(ADDRESS.search(said)) and waits)
s.has("signing out is refused as well", s.command("logout")[1], "cannot log out while using Gemini API key mode")
s.same("and works the same way", s.command(*NO_KEY, "logout"), (0, "Not currently signed in.\n"))
s.end()
