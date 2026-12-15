// A conversation a plugin opened reads its folder and nothing else (the daemon's
// `chat/plugin_tier.rs`). The daemon names the tools it may use in `CM_TOOLS`, read as the
// session starts; every other is refused before it runs, whatever Claude Code itself would
// offer or allow. Sessions without the variable are left alone.
import type { EngineInterface } from 'claude-code';

/** The tools named, or null when the session has no such limit. */
let allowed: ReadonlySet<string> | null = null;

export async function readToolLimit($: EngineInterface) {
  try {
    const named = await $.env.get('CM_TOOLS');
    allowed = typeof named === 'string' ? new Set(named.split(',').map((one) => one.trim())) : null;
  } catch {
    // Not knowing whether the session is a plugin's, no tool runs: refusing beats allowing.
    allowed = new Set();
  }
}

/** The refusal of `tool` in such a conversation; null for a tool it may use, or no limit. */
export function limitOf(tool: string): { decision: 'deny'; reason: string } | null {
  if (allowed === null || allowed.has(tool)) return null;
  return {
    decision: 'deny',
    reason: `${tool} is not available in a conversation a plugin opened.`,
  };
}
