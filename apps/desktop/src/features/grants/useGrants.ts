import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { PluginGrant, PluginGrants } from '@/ipc/types';

export const grantKeys = {
  open: ['grants', 'open'] as const,
  log: ['grants', 'log'] as const,
};

/** As many as the daemon gives at once. */
const LOG_LIMIT = 200;
/** What a session under way did meanwhile, blocked actions above all, sends no event. */
const LOG_REFRESH_MS = 10_000;
/** The question and the bar are not to be missing for want of one answer. */
const RETRIES = 5;
/** How long a press waits for an answer: any longer with nothing to see, and it looks unheard. */
const PRESS_WAIT_MS = 500;

/**
 * The session a plugin holds on this computer, or asks for. Read on connecting and after every
 * reconnection; `plugin.grantsChanged` replaces it whole in between.
 */
export function useGrants(): readonly PluginGrant[] {
  const client = useDaemon();
  const cache = useQueryClient();
  useDaemonEvents((event) => {
    if (event.event === 'plugin.grantsChanged') {
      // An answer still on its way is older than this event.
      void cache.cancelQueries({ queryKey: grantKeys.open, exact: true }, { revert: false });
      cache.setQueryData<PluginGrants>(grantKeys.open, { grants: event.data.grants });
    } else if (event.event === 'snapshot') {
      void cache.invalidateQueries({ queryKey: grantKeys.open, exact: true });
    }
  });
  const { data } = useQuery({
    queryKey: grantKeys.open,
    queryFn: () => client.call('plugin.grants', null),
    // Refused, as by another computer's background service, it stays refused.
    retry: (failures, error) => failures < RETRIES && toApiError(error).code !== 'invalid_request',
  });
  return data?.grants ?? NONE;
}

const NONE: readonly PluginGrant[] = [];

const isIn = ({ grants }: PluginGrants, plugin: string): boolean =>
  grants.some((grant) => grant.plugin === plugin);

/**
 * Whether a plugin holds a session or asks for one, for a press that would end it. `known` is null
 * where the list can't tell: it has not come, could not be read, or had none before a reconnection.
 * `read` then asks the background service, and is null when no answer comes in time for a press.
 */
export function useSessionCheck() {
  const client = useDaemon();
  const cache = useQueryClient();
  // Keeps the list current.
  useGrants();
  const known = (plugin: string): boolean | null => {
    const list = cache.getQueryState<PluginGrants>(grantKeys.open);
    if (list?.data && isIn(list.data, plugin)) return true;
    return list?.data && !list.isInvalidated ? false : null;
  };
  const read = async (plugin: string): Promise<boolean | null> => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = new Promise<null>((resolve) => {
      timer = setTimeout(() => resolve(null), PRESS_WAIT_MS);
    });
    // The list's own read may be many seconds from its next try.
    const answer = await Promise.race([client.call('plugin.grants', null), late]).catch(() => null);
    clearTimeout(timer);
    // What the list has heard meanwhile is newer.
    return known(plugin) ?? (answer && isIn(answer, plugin));
  };
  return { known, read };
}

/** Every session of the last weeks, newest first, the open one too. */
export function useGrantLog() {
  const client = useDaemon();
  const cache = useQueryClient();
  const isOpen = useGrants().length > 0;
  useDaemonEvents((event) => {
    if (event.event === 'plugin.grantsChanged' || event.event === 'snapshot') {
      void cache.invalidateQueries({ queryKey: grantKeys.log, exact: true });
    }
  });
  return useQuery({
    queryKey: grantKeys.log,
    queryFn: () => client.call('plugin.grantLog', { limit: LOG_LIMIT }),
    retry: false,
    refetchOnMount: 'always',
    refetchInterval: isOpen ? LOG_REFRESH_MS : false,
  });
}

/** Whether a plugin ever asked to let someone operate this computer, as far as is remembered. */
export function useHasGrants(): boolean {
  const { data } = useGrantLog();
  return data !== undefined && data.length > 0;
}
