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
