// How the daemon reads an agent's usage, by its kind: from its own records or command, from its
// vendor with the sign-in it keeps on this computer, or not at all.
import type { HostAgent } from '@/ipc/types';

/** The catalog CLIs whose vendor the daemon asks. */
const VENDOR_CLIS: readonly string[] = ['kimi', 'droid', 'qoder'];

export type AgentReading = 'own' | 'vendor' | 'none';

export function agentReadingOf(agent: Pick<HostAgent, 'kind' | 'cli'> | undefined): AgentReading {
  if (!agent) return 'none';
  switch (agent.kind) {
    case 'codex':
    case 'claude_code':
    case 'antigravity':
      return 'own';
    case 'gemini':
      return 'vendor';
    case 'cli':
      return agent.cli && VENDOR_CLIS.includes(agent.cli.id) ? 'vendor' : 'none';
    default:
      return 'none';
  }
}

/** Qoder's sign-in lives in a browser's cookies, which macOS guards with the keychain. */
export function readsBrowserCookies(agent: Pick<HostAgent, 'kind' | 'cli'> | undefined): boolean {
  return agent?.kind === 'cli' && agent.cli?.id === 'qoder';
}
