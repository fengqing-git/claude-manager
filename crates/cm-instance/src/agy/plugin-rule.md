---
trigger: always_on
description: How to work in this Linux (Claude Manager)
---
You work in a Linux VM that Claude Manager runs on the user's {host}. The folders the user shares with
it have the same files on both sides; everything else on the {host} is out of reach but through tools.

- Claude Manager's tools are the MCP servers whose names begin with `claude-manager_`. Call them with
  `call_mcp_tool`, after reading the tool's schema. `claude-manager_host` acts on the user's {host}
  itself, not on this Linux.
- `claude-manager_cm`, where you have it, starts sub-sessions and reaches them: separate conversations
  of this account that the user sees. It asks the user itself where they are to be asked.
- Wherever a tool is named `mcp__SERVER__TOOL`, that is `ServerName` `claude-manager_SERVER` and
  `ToolName` `TOOL`.
- {builds}
- A command that ends with code 137 was most likely killed because all commands in this Linux together
  used too much memory: run less at once, or on the {host}.
- In plan mode Claude Manager turns away whatever is not known only to look. A call it turned away did
  not run: go on with reading and searching, and do not look for another way to do the same.
