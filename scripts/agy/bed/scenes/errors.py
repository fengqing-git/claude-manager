"""What agy makes of the model's errors: words in the answer, in a turn that ends as any other, with no field that
says so. All of a step, between two line breaks and behind a sign: the error itself, a sentence of agy's own, or
whatever the service had it say.

Relied on by the engine, which knows an error by that, and by the words what it is about: a quota, a key, a service
that is full or switched off."""
from bed.model import fail, script
from bed.scene import Scene

RETRY = {"@type": "type.googleapis.com/google.rpc.RetryInfo", "retryDelay": "3600s"}
OFF = "This service has been disabled in this account for violation of Terms of Service."
FULL = "No capacity available for model gemini-4-neon-high on the server"
BUSY = "Our servers are experiencing high traffic right now, please try again in a minute."


def info(reason, **metadata):
    return {"@type": "type.googleapis.com/google.rpc.ErrorInfo", "reason": reason,
            "domain": "cloudcode-pa.googleapis.com", "metadata": metadata}


s = Scene("errors")
a = s.app()
talk, _ = s.open(a)
for name, error, words in (
    ("a quota", fail(429, "You exceeded your current quota, please check your plan and billing details.",
                     "RESOURCE_EXHAUSTED", RETRY), ("Error 429", "RESOURCE_EXHAUSTED")),
    ("a key", fail(400, "API key not valid. Please pass a valid API key.", "INVALID_ARGUMENT"),
     ("Error 400", "API key not valid")),
    ("switched off", fail(403, OFF, "PERMISSION_DENIED"),
     ("Error 403", "disabled in this account for violation of Terms of Service")),
):
    since, end = s.say(a, talk, script([error]))
    s.has(f"{name}: agy says it in the answer", a.said(since), "\n⚠ agent executor error:", *words)
    s.same(f"{name}: and the turn ends as any other", end["stopReason"], "end_turn")
    s.show("  in full", a.said(since))

said = []
for name, error, words in (
    ("a quota with Google's name for it", fail(429, "x", "RESOURCE_EXHAUSTED", info("QUOTA_EXHAUSTED")),
     "You have exhausted your quota on this model."),
    ("credits", fail(429, "x", "RESOURCE_EXHAUSTED", info("INSUFFICIENT_G1_CREDITS_BALANCE")),
     "Your AI credits balance is too low to continue."),
    ("what a company paid ahead", fail(429, "x", "RESOURCE_EXHAUSTED", info("PREPAID_BALANCE_EXHAUSTED")),
     "Your organization is out of prepaid AI credits. Contact your administrator to add more credits."),
    ("who it is", fail(403, "x", "PERMISSION_DENIED", info("VALIDATION_REQUIRED")), "Verification Required"),
    ("no room", fail(429, FULL, "RESOURCE_EXHAUSTED", info("MODEL_CAPACITY_EXHAUSTED")), BUSY),
    ("the service's own words", fail(429, FULL, "RESOURCE_EXHAUSTED",
                                     info("MODEL_CAPACITY_EXHAUSTED", uiMessage="true")), FULL),
    ("a page to object on", fail(403, OFF, "PERMISSION_DENIED",
                                 info("TOS_VIOLATION", uiMessage="true", appeal_url="https://example.com/appeal")),
     f"{OFF}\n\nSubmit Appeal: https://example.com/appeal"),
):
    since, end = s.say(a, talk, script([error]))
    said.append(a.said(since))
    if words == BUSY:
        s.has(f"{name}: a sentence, and the error behind it", said[-1], f"\n⚠ {BUSY} (agent executor error: ", FULL)
        s.same(f"{name}: a line break ends it", said[-1][-1:], "\n")
    else:
        s.same(f"{name}: a sentence instead of the error", said[-1], f"\n⚠ {words}\n")
    s.same(f"{name}: and the turn ends as any other", end["stopReason"], "end_turn")
since, _ = s.load(a, talk)
s.has("all of it is told again as it was", a.said(since), *said)
s.end()
