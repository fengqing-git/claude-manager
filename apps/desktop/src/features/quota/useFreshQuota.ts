import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef } from 'react';
import { AGY, agyStage, agyStatusOf } from '@/features/agyAccount/agyModel';
import { agyQuotaOf } from '@/features/agyAccount/agyQuota';
import { providersOf } from '@/features/claudeChat/provider';
import { codexStage, codexStatusOf } from '@/features/codexAccount/codexModel';
import type { DaemonClient } from '@/ipc/client';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useInstanceQuota } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceQuota, InstanceView, Provider } from '@/ipc/types';
import { usePageActive } from '@/lib/pageVisibility';
import { useNow } from '@/lib/useFormat';

/** As often as the daemon reads it by itself while the agent works. */
const ASK_AFTER_MS = 10 * 60_000;

interface Asking {
  /** Somebody can say how much is used: not of a key, which is paid for by use. */
  isThere(view: InstanceView): boolean;
  readAt(quota: InstanceQuota): string | null | undefined;
  ask(client: Pick<DaemonClient, 'call'>, instance: string): Promise<unknown>;
}

/** Null for one that tells of its own as it works. */
const ASKING: Record<Provider, Asking | null> = {
  claude: null,
  codex: {
    isThere: (view) => {
      const { signIn } = codexStatusOf(view);
      const isOnPlan = signIn.kind === 'signedIn' && !signIn.isKey;
      return codexStage(view) === 'signedIn' && isOnPlan;
    },
    readAt: ({ codex }) => codex?.readAt,
    ask: (client, instance) => client.call('codex.refresh', { instance }),
  },
  antigravity: {
    isThere: (view) => agyStage(view) === 'account' && agyStatusOf(view).problem === undefined,
    readAt: (quota) => agyQuotaOf(quota)?.readAt,
    ask: (client, instance) => client.call('provider.refresh', { instance, provider: AGY }),
  },
};

/** Whether somebody can be asked for a newer reading of that agent's. */
export function canAskQuotaOf(provider: Provider, view: InstanceView): boolean {
  const isRunning = view.status.state.kind === 'running';
  return isRunning && ASKING[provider]?.isThere(view) === true;
}

/** The same of any of the account's agents. */
export function canAskQuota(view: InstanceView): boolean {
  return providersOf(view.instance).some((provider) => canAskQuotaOf(provider, view));
}

/** Has it read anew; what was read last stays where that fails, with its time. */
export async function askQuota(
  client: Pick<DaemonClient, 'call'>,
  provider: Provider,
  instance: string,
): Promise<void> {
  await ASKING[provider]?.ask(client, instance);
}

function isOld(provider: Provider, quota: InstanceQuota, now: number): boolean {
  const readAt = ASKING[provider]?.readAt(quota);
  return !readAt || now - Date.parse(readAt) >= ASK_AFTER_MS;
}

/**
 * Has the quota of `view`'s agents read anew once it is old, while the window is in front. It
 * takes one account and never a list: each agent that is asked keeps its program up for minutes,
 * and with it a good deal of this computer's memory.
 */
export function useFreshQuota(view: InstanceView | null): void {
  const client = useDaemon();
  const queries = useQueryClient();
  const isInFront = usePageActive();
  const looked = isInFront && view !== null && canAskQuota(view) ? view : null;
  const id = looked?.instance.id ?? null;
  const { data } = useInstanceQuota(id, true);
  const now = useNow(60_000, looked !== null);
  const due = (looked && data ? providersOf(looked.instance) : [])
    .filter((provider) => looked && canAskQuotaOf(provider, looked))
    .filter((provider) => data && isOld(provider, data, now))
    .join(' ');
  const asked = useRef<{ id: string | null; of: readonly string[] }>({ id: null, of: [] });
  useEffect(() => {
    const before = asked.current.id === id ? asked.current.of : [];
    const wanted = due.split(' ').filter(Boolean);
    asked.current = { id, of: wanted };
    if (id === null) return;
    // The answer of one leaves the other due as before: that one is asked already.
    for (const provider of wanted.filter((each) => !before.includes(each))) {
      askQuota(client, provider as Provider, id).then(
        () => queries.invalidateQueries({ queryKey: queryKeys.quota(id) }),
        () => {},
      );
    }
  }, [client, queries, id, due]);
}
