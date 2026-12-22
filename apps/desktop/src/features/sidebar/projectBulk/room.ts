// Whether there is memory for one more conversation, by the rules the background service starts an
// agent's task by (`team/scheduler/health.rs`).
import type { DaemonClient } from '@/ipc/client';
import type { HostUsage, InstanceId, LinuxUsage } from '@/ipc/types';

const MIB = 1024 * 1024;
/** What a Claude Code and the programs it runs are reckoned to take. */
export const PER_CONVERSATION = 600 * MIB;
/** One that just started has not taken its share yet, and Linux says how it stands every 10 s. */
export const GROWS_FOR_MS = 15_000;
/** A reading that takes longer holds nothing up. */
const READ_WITHIN_MS = 3_000;

/** Whose memory is short. */
export type Short = 'account' | 'computer';

/** `growing`: the ones started lately. What can't be read never says that it is short. */
export function shortWith(
  linux: Pick<LinuxUsage, 'memoryTotal' | 'memoryUsed'> | null,
  host: Pick<HostUsage, 'memoryAvailable' | 'memoryReserve'> | null,
  growing: number,
): Short | null {
  if (host && host.memoryAvailable < host.memoryReserve) return 'computer';
  if (!linux) return null;
  const free = linux.memoryTotal - linux.memoryUsed;
  return free < PER_CONVERSATION * (growing + 1) ? 'account' : null;
}

export async function shortOfMemory(
  client: Pick<DaemonClient, 'call'>,
  instance: InstanceId,
  growing: number,
): Promise<Short | null> {
  let timer: number | undefined;
  const late = new Promise<null>((resolve) => {
    timer = window.setTimeout(() => resolve(null), READ_WITHIN_MS);
  });
  const [usage, host] = await Promise.all([
    Promise.race([client.call('instance.usage', { instance, linux: true }), late]).catch(
      () => null,
    ),
    Promise.race([client.call('host.usage', null), late]).catch(() => null),
  ]);
  window.clearTimeout(timer);
  return shortWith(usage?.linux ?? null, host, growing);
}
