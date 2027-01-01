# Claude Manager's plugin for agy

Claude Manager writes this folder: its tools (`mcp_config.json`), the hook that keeps builds and plan
mode in their place (`hooks.json`), and what agy is told of this Linux (`rules/`). It is written anew,
as a whole, whenever something in it changes. **Whatever you change or put in here is lost then.** Your
own servers, hooks, rules and plugins belong in the files beside it, which Claude Manager never
touches:

- `~/.gemini/config/mcp_config.json`
- `~/.gemini/config/hooks.json`
- `~/.gemini/GEMINI.md` and `~/.gemini/config/rules/`
- another folder in `~/.gemini/config/plugins/`

To go without it: `agy plugin disable claude-manager`. Claude Manager's tools are gone then, and plan
mode is no more than a request to the model. `agy plugin enable claude-manager` brings both back. If
you delete the folder, Claude Manager writes it again when this Linux starts the next time.
