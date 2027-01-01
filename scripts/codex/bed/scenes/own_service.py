"""An account whose settings name a service of its own, as a gateway: nobody is signed in, and it works all the same.

Relied on by crates/cm-daemon/src/codex/reading.rs, crates/cm-daemon/src/codex/look.rs
"""
from bed.events import message
from bed.model import PORT, Refusal
from bed.scene import CODEX_HOME, WORK, Scene

GATEWAY = f"http://127.0.0.1:{PORT}/v1"
PLAIN = 'model = "gpt-5.5"\n'
KEYS = {
    "a key in the settings": 'experimental_bearer_token = "made-up"',
    "a key in the environment": 'env_key = "RELAY_KEY"',
    "no key at all": "",
}
MISSING = 'env_key = "RELAY_KEY_NOBODY_SET"'
# What each sends while nobody is signed in, and beside a key of OpenAI's.
HEADERS = {
    "a key among the headers": ('http_headers = { Authorization = "Bearer made-up" }',
                                ("Bearer made-up", None), ("Bearer signed-in", None)),
    "one in a header of its own": ('http_headers = { "api-key" = "made-up" }',
                                   (None, "made-up"), ("Bearer signed-in", "made-up")),
    "one from the environment": ('env_http_headers = { "api-key" = "RELAY_KEY" }',
                                 (None, "made-up"), ("Bearer signed-in", "made-up")),
}

s = Scene("own_service")


def settings(text):
    with open(f"{CODEX_HOME}/config.toml", "w") as file:
        file.write(text)


def relay(key):
    return (f'{PLAIN}model_provider = "relay"\n[model_providers.relay]\nname = "relay"\nbase_url = "{GATEWAY}"\n'
            f"{key}\nrequest_max_retries = 0\nstream_max_retries = 0\n")


def told(client):
    """What the app goes by."""
    answer = client.result("account/read", {"refreshToken": False})
    status = client.result("getAuthStatus", {"includeToken": False, "refreshToken": False})
    return answer["account"], answer["requiresOpenaiAuth"], status["authMethod"]


def tells(client):
    """Which service the settings name, and what they have for it, by what the app reads of them."""
    config = client.result("config/read", {"includeLayers": False})["config"]
    name = config["model_provider"]
    service = (config.get("model_providers") or {}).get(name) or {}
    return name, bool(service.get("env_key")), bool(service.get("experimental_bearer_token"))


def sent(client):
    """What a conversation lets itself in with."""
    s.model.clear()
    s.model.reply(message("hello"))
    asking = client.result("thread/start", {"cwd": WORK, "approvalPolicy": "never", "sandbox": "danger-full-access"})
    since, turn = s.say(client, asking["thread"]["id"], "hi")
    s.same("  and it works", turn and turn["status"], "completed")
    return tuple(s.model.headers[-1].get(name) for name in ("authorization", "api-key"))


NOBODY = (None, True, None)
OWN = (None, False, None)
ASKS = "requires_openai_auth = true"

s.step("the settings change while it runs")
settings(PLAIN)
program, path = s.server(env={"RELAY_KEY": "made-up"})
a = s.join("a", path)
s.same("nobody is signed in, and somebody has to be", told(a), NOBODY)
for what, key in KEYS.items():
    settings(relay(key))
    s.same(f"a gateway with {what} needs no sign-in", told(a), OWN)
    s.model.clear()
    s.model.reply(message("hello"))
    thread = a.result("thread/start", {"cwd": WORK, "approvalPolicy": "never", "sandbox": "danger-full-access"})
    s.same("a conversation works with it", thread["modelProvider"], "relay")
    since, turn = s.say(a, thread["thread"]["id"], "hi")
    s.same("and gets its answer", turn and turn["status"], "completed")

s.step("a gateway that asks for OpenAI's sign-in too")
for what, key, has in (("a key in the settings", KEYS["a key in the settings"], (False, True)),
                       ("a key in the environment", KEYS["a key in the environment"], (True, False))):
    settings(relay(f"{key}\n{ASKS}"))
    s.same(f"with {what} it says that somebody has to be signed in", told(a), NOBODY)
    s.same("the settings say that it has one", tells(a), ("relay", *has))
    s.model.clear()
    s.model.reply(message("hello"))
    asking = a.result("thread/start", {"cwd": WORK, "approvalPolicy": "never", "sandbox": "danger-full-access"})
    since, turn = s.say(a, asking["thread"]["id"], "hi")
    s.same("and it works all the same", turn and turn["status"], "completed")
for what, (key, alone, _) in HEADERS.items():
    settings(relay(f"{key}\n{ASKS}"))
    s.same(f"with {what} it says that somebody has to be signed in", told(a), NOBODY)
    s.same("and sends that key", sent(a), alone)
settings(relay(ASKS))
s.same("without a key the settings say that too", (told(a), tells(a)), (NOBODY, ("relay", False, False)))
service = a.result("config/read", {"includeLayers": False})["config"]["model_providers"]["relay"]
s.same("and that it asks for a sign-in, and where that goes",
       (service.get("requires_openai_auth"), service.get("base_url")), (True, GATEWAY))
settings(relay(KEYS["no key at all"]))

s.step("a key the gateway turns down")
s.model.clear()
s.model.reply(Refusal(401, {"error": {"message": "made up", "type": "invalid_request_error", "code": "invalid_api_key"}}))
since, turn = s.say(a, thread["thread"]["id"], "hi")
error = (turn or {}).get("error") or {}
s.same("the turn says that it was turned down", error.get("codexErrorInfo"),
       {"httpConnectionFailed": {"httpStatusCode": 401}})
s.same("it still needs no sign-in", told(a), OWN)

s.step("a key in a variable that nobody set")
settings(relay(MISSING))
s.same("the account says nothing of it", told(a), OWN)
thread = a.result("thread/start", {"cwd": WORK, "approvalPolicy": "never", "sandbox": "danger-full-access"})
since, turn = s.say(a, thread["thread"]["id"], "hi")
error = (turn or {}).get("error") or {}
s.check("the turn names the variable", "Missing environment variable: `RELAY_KEY_NOBODY_SET`" in error.get("message", ""))

s.step("beside a key of OpenAI's")
settings(PLAIN)
a.result("account/login/start", {"type": "apiKey", "apiKey": "signed-in"})
s.same("the key counts", told(a), ({"type": "apiKey"}, True, "apikey"))
settings(relay(KEYS["a key in the settings"]))
s.same("the gateway comes first", told(a)[:2], OWN[:2])
settings(relay(ASKS))
s.same("one that asks for a sign-in gets that key", (told(a)[:2], tells(a)[0]), (({"type": "apiKey"}, True), "relay"))
for what, (key, _, beside) in HEADERS.items():
    settings(relay(f"{key}\n{ASKS}"))
    s.same(f"with {what} it sends the one it is signed in with", sent(a), beside)
settings(PLAIN)
s.same("and is gone with the settings", told(a), ({"type": "apiKey"}, True, "apikey"))
program.terminate()
program.wait()
s.end()
