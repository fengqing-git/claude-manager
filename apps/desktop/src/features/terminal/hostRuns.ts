// Whether the conversation in a host still runs: its terminal's program does or, where it has no
// terminal, the daemon's link with its agent, which is made again by itself when it fails, or as
// the next message needs it.
import { hasTerminal, restsWhenIdle } from '@/features/claudeChat/provider';
import type { ChatHost } from '@/ipc/types';
import { isRoleRunning } from './chatHosts';

/** Its program made room for another conversation's, with nothing broken: it is open all the same. */
export function isResting({ provider, engine, state, bridge, recovery }: ChatHost): boolean {
  if (!restsWhenIdle(provider) || engine !== 'daemon' || state.kind !== 'live') return false;
  const isBroken = recovery?.state === 'rebuilding' || recovery?.state === 'stopped';
  return bridge?.state.kind === 'exited' && !isBroken;
}

export function isConversationRunning(host: ChatHost): boolean {
  if (hasTerminal(host.provider)) return isRoleRunning(host.terminal);
  if (host.state.kind !== 'live') return false;
  return isRoleRunning(host.bridge) || host.recovery?.state === 'rebuilding' || isResting(host);
}
