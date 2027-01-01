"""Two conversations in different folders in one program: each is told the instructions of both.

Relied on by the app starting a program for each conversation."""
from bed.folders import rules_in_two

s, seen = rules_in_two("twocwd")
s.same("each hears both", set(seen), {("RULES-OF-pa", "RULES-OF-pb")})
s.end()
