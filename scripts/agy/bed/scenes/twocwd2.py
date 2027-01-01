"""The same where agy itself starts a program for each: every one hears its own.

Relied on by the app starting a program for each conversation."""
from bed.folders import rules_in_two

s, seen = rules_in_two("twocwd2", "--process-per-session")
s.same("each hears its own", seen, [("RULES-OF-pa",), ("RULES-OF-pb",), ("RULES-OF-pa",)])
s.end()
