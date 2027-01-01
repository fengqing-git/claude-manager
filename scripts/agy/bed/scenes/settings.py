"""What agy makes of settings that are written wrong: one list of rules that is none, and it drops all of them, those
that forbid as well; and settings that want a key hold every other sign-in back.

Relied on by our own check of the settings, which names the file then, and by signing in with Google after a key."""
from bed.model import run, say, script
from bed.scene import CLI, SETTINGS, WORK, Scene, write

FORBID = ["command(rm)"]
s = Scene("settings")


def is_forbidden(name, rules):
    """Whether a command that a rule forbids is refused; else the person is asked."""
    write(SETTINGS, {"modelProvider": "gemini", "permissions": rules})
    a = s.app(name)
    talk, _ = s.open(a)
    since, _ = s.say(a, talk, script([run("rm -f /tmp/nothing")], [say("end")]))
    a.close()
    refused = "Matches user-configured deny rule" in s.model.outputs()[-1]
    s.check(f"{name}: it is refused or asked for, one of both", refused != bool(a.questions(since)))
    return refused


for name, rules in (("a rule", {}), ("beside no list at all", {"allow": None}), ("beside a word nobody knows", {"other": 3}),
                    ("beside a rule nobody understands", {"allow": ["no such rule(("]}), ("beside a rule that is none", {"allow": [None]})):
    s.same(f"{name}: it counts", is_forbidden(name, {**rules, "deny": FORBID}), True)
for name, rules in (("beside a text", {"allow": "command(ls)"}), ("beside another text", {"ask": "x"}),
                    ("beside a number", {"allow": [3]}), ("beside a text in capitals", {"Allow": "x"})):
    s.same(f"{name}: no rule counts", is_forbidden(name, {**rules, "deny": FORBID}), False)

s.step("how it signs in")
new = {"cwd": WORK, "mcpServers": []}
write(SETTINGS, {"modelProvider": None})
a = s.app("null", env={"GEMINI_API_KEY": ""})
s.same("no provider at all is as good as none", a.ask("authenticate", {"methodId": "gemini-api-key", "_meta": {"apiKey": "x"}}).get("result"), {})
s.check("and a conversation opens", "result" in a.ask("session/new", new))
a.close()
write(f"{CLI}/antigravity-oauth-token", {"token": {
    "access_token": "made-up", "token_type": "Bearer", "refresh_token": "made-up", "expiry": "2099-01-01T00:00:00Z"}})
s.configure()
b = s.app("google", env={"GEMINI_API_KEY": ""})
s.same("while the settings want a key, an account does not count", b.ask("session/new", new)["error"]["message"], "Authentication required")
s.has("which agy says elsewhere", s.command("login", "--status", env={"GEMINI_API_KEY": ""})[1], "GEMINI_API_KEY environment variable is not set")
s.end()
