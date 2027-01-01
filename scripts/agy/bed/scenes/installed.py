"""Our own scripts with the real package: it comes in, cut off once on the way, answers, talks through our launcher
with a key and an address of the person's, in a terminal as well, and goes again without their conversations.

Relied on by crates/cm-instance/src/agy: it is the only place where those scripts meet the real program."""
import os
import signal
import subprocess
import time

from bed import ours
from bed.model import run, say, script
from bed.terminal import DOWN, ENTER, RIGHT, Terminal
from bed.scene import CLI, HOME, OUT, SETTINGS, WORK, Scene, read, write

RELEASES = "/usr/local/lib/cm/agy"
version = ours.release().version
s = Scene("installed")
# Nobody can change groups in the box, and we are the account's user already.
write(f"{HOME}/bin/setpriv", '#!/bin/sh\nshift 3\nexec "$@"\n')
os.chmod(f"{HOME}/bin/setpriv", 0o755)
os.environ["PATH"] = f"{HOME}/bin:/usr/bin:/bin"

s.step("it comes in")
google = ours.Download("/opt/package.tar.gz")
size = os.path.getsize("/opt/package.tar.gz")
with open(f"{OUT}/installed_first.txt", "w") as said:
    first = subprocess.Popen(["sh", "-c", ours.install(google.url)], stdout=said, start_new_session=True)
while google.sent < size // 2 and first.poll() is None:
    time.sleep(0.001)
os.killpg(first.pid, signal.SIGKILL)
first.wait()
time.sleep(0.2)
before = google.sent
s.check("cut off on the way", before < size and not os.path.exists(f"{RELEASES}/current"))
code, said, why = ours.run(ours.install(google.url))
s.same("the next one gets there", (code, said.splitlines()[-1:], why), (0, [f"installed {version}"], ""))
s.check("and fetches no more than was missing, and what was on its way", google.sent - size < size // 4)
s.show("sent in all, of", [google.sent, size])
s.same("nothing else is left there", sorted(os.listdir(RELEASES)), sorted([version, "current"]))
s.same("again there is nothing to do", ours.run(ours.install("http://127.0.0.1:9"))[:2], (0, f"installed {version}\n"))
s.same("our files", ours.run(ours.files()), (0, f"installed {version}\n", ""))

s.step("the key")
os.remove(SETTINGS)
s.same("nobody is signed in", ours.run(ours.sign_in())[1], "nothing\n")
host = s.model.url.removeprefix("http://")
kept = f"key=made-up-key\nbase={s.model.url}\nhost={host}\nend\n"
s.same("it is kept, and agy told to go by it", ours.run(ours.key("keep"), kept), (0, "", ""))
s.same("which is all that is told of it", ours.run(ours.sign_in())[1], f"key {host}\n")

s.step("a conversation")
nothing = {"GEMINI_API_KEY": "somebody-elses", "GOOGLE_GEMINI_BASE_URL": "http://127.0.0.1:9"}
a = s.app(program=(ours.LAUNCHER, "acp"), env=nothing)
s.same("it is the official one", a.hello["result"]["agentInfo"]["version"], version)
talk, _ = s.open(a)
since, end = s.say(a, talk, script([run("tr '\\0' '\\n' </proc/$PPID/environ | grep ^AGY")], [say("It works.")]))
s.same("the model answers", (a.said(since), end["stopReason"]), ("It works.", "end_turn"))
s.has("agy has what our launcher sets", s.model.outputs()[-1], "AGY_CLI_DISABLE_AUTO_UPDATE=true", "AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true")
s.same("the key goes to the address", {one["headers"].get("X-Goog-Api-Key") for one in s.model.asked}, {"made-up-key"})
s.same("and it ends with what started it", a.close(), 0)
said = subprocess.run([ours.LAUNCHER, "login", "--status"], capture_output=True, text=True).stdout
s.same("agy says so itself", said, "Signed in via Gemini API key (GEMINI_API_KEY).\n")
ours.run(f"{ours.SETTINGS} change", '{"modelProvider": null}')
said = subprocess.run([ours.LAUNCHER, "login", "--status"], capture_output=True, text=True, env={**os.environ, **nothing}).stderr
s.has("and that nobody is once the person takes the setting out", said, "not signed in")
ours.run(ours.key("keep"), kept)
settings = read(SETTINGS)
write(SETTINGS, "{ not json")
done = subprocess.run([ours.LAUNCHER, "acp"], stdin=subprocess.DEVNULL, capture_output=True, text=True)
s.same("with settings it cannot read it does not start", (done.returncode, done.stdout), (78, ""))
s.has("and says which", done.stderr, f"agy cannot read {SETTINGS}: line 1, column 3")
write(SETTINGS, settings)

s.step("in a terminal")
words, TYPED = "my very private words", ".gemini/antigravity-cli/history.jsonl"


def files_with(what):
    """Those of the person's that have it in them."""
    found = subprocess.run(["grep", "-rlF", what, HOME], capture_output=True, text=True).stdout
    return sorted(line.removeprefix(f"{HOME}/") for line in found.splitlines())


write(SETTINGS, {"modelProvider": "gemini", "trustedWorkspaces": [WORK]})
screen = Terminal("/usr/local/bin/agy", env=nothing)
s.check("it asks for its colours the first time", screen.shows("Choose your color scheme"))
screen.press(ENTER)
s.check("then whether Google may use what is said, where nothing is ticked", screen.shows("[ ] Yes, I agree"))
for keys in (DOWN, RIGHT):
    screen.press(keys)
at = screen.press(ENTER)
s.check("and is ready", screen.shows("? for shortcuts", at))
s.check("it goes by the person's key", screen.shows("Gemini API key"))
at = screen.press(words)
screen.press(ENTER)
s.check("the model answers", screen.shows("No script. You said:", at))
s.check("and it ends with Ctrl+C", screen.close())
s.check("every word that was typed is written down", TYPED in files_with(words))

s.step("it goes, and comes again")
write(f"{HOME}/.gemini/GEMINI.md", "mine\n")
write(f"{CLI}/antigravity-oauth-token", "made-up-token")
s.same("removed, and all of agy's is known to be its own", ours.run(ours.remove(False)), (0, "", ""))
s.check("what was typed stays with the conversations", TYPED in files_with(words))
left = [path for path in (RELEASES, "/usr/local/bin/agy", ours.LAUNCHER, "/var/lib/cm/agy", f"{CLI}/antigravity-oauth-token")
        if os.path.lexists(path)]
s.same("with the key and the sign-in", left, [])
s.same("the person's words stay", read(f"{HOME}/.gemini/GEMINI.md"), "mine\n")
s.same("back again", [ours.run(ours.install(google.url))[0], ours.run(ours.files())[0], ours.run(ours.key("keep"), kept)[0]], [0, 0, 0])
b = s.app("b", program=(ours.LAUNCHER, "acp"), env=nothing)
since, answer = s.load(b, talk)
s.check("the conversation is still there", "result" in answer and "It works." in b.said(since))
_, end = s.say(b, talk, script([say("And goes on.")]))
s.same("and goes on", end["stopReason"], "end_turn")
b.close()
s.same("with them it goes whole", ours.run(ours.remove(True)), (0, "", ""))
s.same("but for the settings", sorted(os.listdir(CLI)), ["settings.json"])
s.same("and with it every word", files_with(words), [])
write(f"{CLI}/mine.py", "mine")
s.same("what nobody knows whose it is is set aside, and that is said", ours.run(ours.remove(True)),
       (0, "set aside ~/.gemini/removed-antigravity-cli\n", ""))
s.end()
