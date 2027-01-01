#!/usr/bin/env python3
"""Rehearses what the app relies on with the official agy: scenes with a made-up model and no account,
offline, each in a box and a home of its own.

  scenes.py [SCENE]...             every one without a name, with the release the app goes with
  scenes.py --quick                all but those that wait for minutes
  scenes.py --package FOLDER       with another release, unpacked: a folder with `agy` in it
  scenes.py --compare FOLDER       and with that one as well: what each says that the other does not
  scenes.py --record FOLDER [SCENE]...   also leaves what was said there, as samples for tests

A scene checks each thing itself, and after each it is seen whether agy wrote something in `~/.gemini`
that nobody has looked at (`names.py`). One that goes wrong is tried once more on its own, as a computer
with other work can be too slow for it. All that was said is kept in target/agy/scenes.

Needs Linux, bubblewrap and curl; downloads the release from Google (about 130 MB) unless it is there.
"""

import argparse
import ast
from collections import namedtuple
from concurrent.futures import ThreadPoolExecutor, as_completed
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import box  # noqa: E402
import names as agys  # noqa: E402
import official  # noqa: E402
import pin  # noqa: E402
import samples  # noqa: E402

HERE = Path(__file__).resolve().parent
BED = HERE / "bed"
INSTANCE = pin.REPO / "crates/cm-instance/src"
HEAVY = pin.REPO / "crates/cm-model/src/heavy_command/table.json"
GUEST = pin.REPO / "apps/desktop/guest"
# Longer than any of them takes, on a busy computer too.
LIMIT = 600
# They wait for agy's own limits.
SLOW = re.compile(r"^# slow\b", re.M)
# They measure, or need the whole computer.
ALONE = re.compile(r"^# alone\b", re.M)
WRONG = re.compile(r"^WRONG (.*)$", re.M)

Result = namedtuple("Result", "name seconds wrong said")


def say(text=""):
    print(text, flush=True)


def every():
    return sorted(path.stem for path in (BED / "scenes").glob("*.py"))


def source(name):
    return (BED / "scenes" / f"{name}.py").read_text(encoding="utf-8")


def about(name):
    """What a scene looks at, and what of the app goes by it."""
    looks, _, relies = (ast.get_docstring(ast.parse(source(name))) or "").partition("Relied on by")
    return " ".join(looks.split()), " ".join(relies.split())


def left_by(home, out):
    """What agy wrote in `~/.gemini` that is on none of our lists. What the scene put there itself is in a
    list that it left (`bed/scene.py`)."""
    put = out / "put.txt"
    return agys.strangers(home / ".gemini", put.read_text(encoding="utf-8").splitlines() if put.exists() else ())


def play(name, package, folder, archive=None):
    """One go at a scene: what it got wrong, and the file with all that it said."""
    # Not in the cache: that can be in a folder shared with a Mac, which is slow.
    home, out = Path(tempfile.mkdtemp(prefix="agy-scene-")), folder / "out"
    for made in (home / "work", home / "local", out):
        made.mkdir(parents=True)
    said = out / f"{name}.txt"
    binds = ["--ro-bind", str(BED), "/bed/bed", "--ro-bind", str(INSTANCE), "/bed/instance"]
    binds += ["--ro-bind", str(GUEST), "/bed/guest"]
    binds += ["--ro-bind", str(HERE / "pin.py"), "/bed/pin.py", "--bind", str(out), "/out"]
    binds += ["--ro-bind", str(HEAVY), "/bed/heavy-commands.json"]
    # Where our own scripts install it; empty but for the scene of that.
    binds += ["--bind", str(home / "local"), "/usr/local"]
    binds += ["--ro-bind", str(archive), "/opt/package.tar.gz"] if archive else []
    env = {"PYTHONPATH": "/bed", "PYTHONDONTWRITEBYTECODE": "1", "PYTHONUNBUFFERED": "1", "BED_OUT": "/out"}
    line = box.words(package, home, "python3", f"/bed/bed/scenes/{name}.py", binds=binds, env=env)
    began = time.monotonic()
    with said.open("wb") as file:
        try:
            code = subprocess.run(
                line, stdin=subprocess.DEVNULL, stdout=file, stderr=subprocess.STDOUT, timeout=LIMIT
            ).returncode
        except subprocess.TimeoutExpired:
            code = f"nothing after {LIMIT} s"
    seconds = time.monotonic() - began
    unknown = left_by(home, out)
    shutil.rmtree(home, ignore_errors=True)
    text = said.read_text(encoding="utf-8", errors="replace")
    wrong = WRONG.findall(text)
    if code and not wrong:
        wrong = [f"it broke off ({code}): {text.strip().splitlines()[-1] if text.strip() else 'not a word'}"]
    wrong += [f"all that agy writes in ~/.gemini is known: {one} is new (scripts/agy/names.py)" for one in unknown]
    return Result(name, seconds, wrong, said)


def tell(result):
    say(f"  {'WRONG' if result.wrong else 'ok   '} {result.name:16} {result.seconds:5.1f} s")


def rehearse(package, folder, names, at_once=None, archive=None):
    """Runs the scenes and says how each goes. Those that went wrong twice are explained."""
    alone = [name for name in names if ALONE.search(source(name))]
    results = {}
    with ThreadPoolExecutor(at_once or (os.cpu_count() or 1)) as pool:
        played = [pool.submit(play, name, package, folder / name, archive) for name in names if name not in alone]
        for one in as_completed(played):
            results[one.result().name] = one.result()
            tell(one.result())
    for name in alone:
        results[name] = play(name, package, folder / name, archive)
        tell(results[name])
    for name in [name for name in names if results[name].wrong]:
        results[name] = play(name, package, folder / f"{name}-again", archive)
        tell(results[name])
    wrong = [results[name] for name in names if results[name].wrong]
    for result in wrong:
        looks, relies = about(result.name)
        say(f"\n{result.name}: {looks}")
        for what in result.wrong:
            say(f"  no longer so: {what}")
        say(f"  relied on by {relies}")
        say(f"  all that it said: {result.said}")
    say(f"\n{len(names) - len(wrong)} of {len(names)} scenes go as the app relies on")
    return [results[name] for name in names]


def recordings(results):
    return {result.name: result.said.with_suffix(".jsonl") for result in results}


def compare(before, after):
    """What the messages of one release have that those of the other never had."""
    for title, forms in zip(("Said by the other one alone", "Said by this one alone"), samples.compare(before, after)):
        say(f"\n{title}: {len(forms) or 'nothing'}")
        for form, where in forms.items():
            say(f"  {form}    ({', '.join(where[:3])}{', …' if len(where) > 3 else ''})")


def new_folder(cache):
    return cache.resolve() / "scenes" / f"{time.strftime('%m%d-%H%M%S')}-{os.getpid()}"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("names", nargs="*", metavar="SCENE")
    parser.add_argument("--quick", action="store_true")
    parser.add_argument("--package", type=Path)
    parser.add_argument("--compare", type=Path)
    parser.add_argument("--record", type=Path)
    parser.add_argument("--at-once", type=int)
    parser.add_argument("--cache", type=Path, default=official.default_cache())
    given = parser.parse_args()
    unknown = sorted(set(given.names) - set(every()))
    if unknown:
        parser.error(f"there is no scene called {', '.join(unknown)}")
    names = given.names or [name for name in every() if not (given.quick and SLOW.search(source(name)))]
    release, archive = pin.read(), None
    if not given.package or "installed" in names:
        archive = official.package_of(release, given.cache)
    package = given.package or official.place_of(release, given.cache)
    folder = new_folder(given.cache)
    results = rehearse(package.resolve(), folder, names, given.at_once, archive)
    if given.record:
        for result in results:
            if not result.wrong:
                samples.keep(result.said.with_suffix(".jsonl"), given.record / f"{result.name}.jsonl")
    if given.compare:
        say(f"\nThe same with {given.compare}")
        others = rehearse(given.compare.resolve(), folder / "other", names, given.at_once, archive)
        compare(recordings(others), recordings(results))
    return any(result.wrong for result in results)


if __name__ == "__main__":
    sys.exit(main())
