"""Keys that nobody uses any more, in the first message and in the title the model gives: what is said keeps the
person's words, and the list has none of them.

Relied on by the list of conversations (crates/cm-instance/src/agy/conversations.py)."""
from bed import ours
from bed.model import is_for_a_title, say
from bed.scene import KEY, WORK, Scene

OLD = "AIza" + "Fake-" * 7
s = Scene("keylist", settings={"trustedWorkspaces": [WORK]},
          acts=lambda body: [say(f"Rotate {OLD}" if is_for_a_title(body) else "I see.")])
ours.launcher(s.key)
a = s.app()
talk, _ = s.open(a)
words = f"GEMINI_API_KEY=old-one is refused, and {OLD} too"
s.say(a, talk, words)
a.close()
listed = ours.ask("look")[0]
s.show("listed", listed)
s.same("the title", listed["title"], "Rotate •••")
s.same("the first words", listed["words"], "GEMINI_API_KEY=••• is refused, and ••• too")
told = [one["params"]["update"] for one in ours.ask("past", conversation=talk) if one.get("method") == "session/update"]
s.same("what the person said is known by its words",
       [one["content"]["text"] for one in told if one["sessionUpdate"] == "user_message_chunk"], [words])
s.check("nor is there the one in use", KEY not in str(listed))
s.end()
