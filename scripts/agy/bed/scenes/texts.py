"""Which files with instructions agy reads, which skills it finds, and where what a client adds goes.

Relied on by the editor for instructions, and by what a crew adds to a member's."""
import json

from bed.scene import CONFIG, HOME, WORK, Scene, write

GEMINI = f"{HOME}/.gemini"
RULE = "---\ntrigger: always_on\n---\n"
TEXTS = {
    f"{WORK}/AGENTS.md": True, f"{WORK}/GEMINI.md": True, f"{WORK}/.agents/rules/r.md": True,
    f"{GEMINI}/GEMINI.md": True, f"{GEMINI}/AGENTS.md": True, f"{CONFIG}/AGENTS.md": True, f"{CONFIG}/rules/g.md": True,
    f"{WORK}/CLAUDE.md": False, f"{HOME}/.claude/CLAUDE.md": False, f"{HOME}/.codex/AGENTS.md": False,
    f"{GEMINI}/antigravity-cli/AGENTS.md": False, f"{HOME}/.agents/AGENTS.md": False, "/etc/antigravity/AGENTS.md": False,
}
SKILLS = {
    f"{WORK}/.agents/skills": True, f"{HOME}/.agents/skills": True, f"{CONFIG}/skills": True, f"{GEMINI}/skills": True,
    f"{HOME}/.claude/skills": False, f"{HOME}/.codex/skills": False, f"{WORK}/.claude/skills": False,
}
for number, path in enumerate(TEXTS):
    write(path, f"{RULE if '/rules/' in path else ''}Always say MARK-{number}-X.\n")
for number, folder in enumerate(SKILLS):
    write(f"{folder}/skill-{number}/SKILL.md", f"---\nname: skill-{number}\ndescription: SKILL-{number}-X\n---\n")
write(f"{WORK}/.mcp.json", {"mcpServers": {"claude-one": {"command": "/usr/bin/false"}}})

s = Scene("texts")
a = s.app()
talk, _ = s.open(a, _meta={"antigravity": {"systemPrompt": {"append": "APPENDED-BY-CLIENT"}}})
s.say(a, talk, "hello")
body = s.model.talks()[-1]
told = json.dumps(body, ensure_ascii=False)
for number, (path, is_read) in enumerate(TEXTS.items()):
    s.same(f"{'reads' if is_read else 'leaves'} {path}", f"MARK-{number}-X" in told, is_read)
for number, (folder, is_read) in enumerate(SKILLS.items()):
    s.same(f"{'finds' if is_read else 'leaves'} the skills in {folder}", f"SKILL-{number}-X" in told, is_read)
s.has("what a client adds goes at the end of agy's own words", json.dumps(body["systemInstruction"]), "APPENDED-BY-CLIENT")
s.check("another agent's servers of tools are left alone", "claude-one" not in told)
s.end()
