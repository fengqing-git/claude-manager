// One account's authorization under way, or the one that just ended (docs/engines.md).
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useCallback, useMemo, useRef, useState } from 'react';
import { create } from 'zustand';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type {
  ApiError,
  ClaudeEngine,
  EngineAuthorization,
  EngineAuthorizationState,
  InstanceId,
} from '@/ipc/types';

export function isOver(state: EngineAuthorizationState): boolean {
  return state.kind !== 'starting' && state.kind !== 'waiting' && state.kind !== 'checking';
}

/** The account's authorization that runs, else the one that started last. */
export function latestOf(
  list: readonly EngineAuthorization[],
  instance: InstanceId,
  engine?: ClaudeEngine,
): EngineAuthorization | null {
  const own = list.filter(
    (each) => each.instance === instance && (engine === undefined || each.engine === engine),
  );
  const newest = (some: readonly EngineAuthorization[]) =>
    some.toSorted((a, b) => b.startedAt.localeCompare(a.startedAt))[0] ?? null;
  return newest(own.filter((each) => !isOver(each.state))) ?? newest(own);
}

const NONE: EngineAuthorization[] = [];

/** Every authorization under way, and those that just ended; events keep it current. */
export function useAuthorizations(): readonly EngineAuthorization[] {
  const { data = NONE } = useQuery<EngineAuthorization[]>({
    queryKey: queryKeys.authorizations,
    queryFn: () => NONE,
    initialData: NONE,
    staleTime: Number.POSITIVE_INFINITY,
  });
  return data;
}

/** Those asked for while only the official page knew as whom, wherever on the page that was. */
const useUnnamed = create<{ ids: readonly string[] }>()(() => ({ ids: [] }));

export interface EngineSignIn {
  /** The one under way for this engine, or the one that ended while this view looked on. */
  authorization: EngineAuthorization | null;
  /** Only the official page knows as whom (`EngineSignInRequest`). */
  isUnnamed: boolean;
  /** It was started from this view, not from elsewhere. */
  isOwn: boolean;
  isRunning: boolean;
  /** The request to start one is on its way. */
  isStarting: boolean;
  /** It could not even start. */
  error: ApiError | null;
  start: (asked?: { isUnnamed?: boolean }) => void;
  submitCode: (code: string) => Promise<boolean>;
  openPage: () => void;
  cancel: () => void;
  /** Puts an ended one out of sight. */
  forget: () => void;
}

/**
 * Signing Claude Code in to one of the account's engines. What ended before this view came up is
 * not its news: only an authorization that runs, or that it saw running, shows.
 */
export function useEngineSignIn(instance: InstanceId, engine: ClaudeEngine): EngineSignIn {
  const client = useDaemon();
  const queryClient = useQueryClient();
  const showError = useErrorToast();
  const list = useAuthorizations();
  const [isStarting, setStarting] = useState(false);
  const [error, setError] = useState<ApiError | null>(null);
  const [hidden, setHidden] = useState<string | null>(null);
  const [asksUnnamed, setAsksUnnamed] = useState(false);
  const [own, setOwn] = useState<string | null>(null);
  const unnamed = useUnnamed((store) => store.ids);
  const latest = latestOf(list, instance, engine);
  const seen = useRef<string | null>(null);
  if (latest && !isOver(latest.state)) seen.current = latest.id;
  const authorization =
    latest && latest.id !== hidden && (!isOver(latest.state) || seen.current === latest.id)
      ? latest
      : null;
  const id = authorization?.id ?? null;
  const isRunning = authorization !== null && !isOver(authorization.state);
  // Its first event may come before it is known here which one was started.
  const isUnnamed = id === null || isStarting ? asksUnnamed : unnamed.includes(id);
  const isOwn = id !== null && id === own;

  const start = useCallback(
    ({ isUnnamed: asUnnamed = false }: { isUnnamed?: boolean } = {}) => {
      setError(null);
      setStarting(true);
      setAsksUnnamed(asUnnamed);
      client
        .call('engine.authorize', { instance, engine })
        .then((started) => {
          // It may end before its first event is drawn; it is this view's all the same.
          seen.current = started.id;
          setOwn(started.id);
          if (asUnnamed) useUnnamed.setState(({ ids }) => ({ ids: [...ids, started.id] }));
          // Nothing this call brings is newer than an event.
          queryClient.setQueryData<EngineAuthorization[]>(queryKeys.authorizations, (known = []) =>
            known.some((each) => each.id === started.id) ? known : [...known, started],
          );
        })
        .catch((reason: unknown) => setError(toApiError(reason)))
        .finally(() => setStarting(false));
    },
    [client, queryClient, instance, engine],
  );

  const submitCode = useCallback(
    async (code: string) => {
      if (id === null) return false;
      try {
        await client.call('engine.submitCode', { id, code });
        return true;
      } catch (reason) {
        showError(reason, { instanceId: instance });
        return false;
      }
    },
    [client, id, instance, showError],
  );
  const openPage = useCallback(() => {
    if (id === null) return;
    client
      .call('engine.openPage', { id })
      .catch((reason: unknown) => showError(reason, { instanceId: instance }));
  }, [client, id, instance, showError]);
  const cancel = useCallback(() => {
    if (id === null) return;
    setHidden(id);
    client
      .call('engine.cancel', { id })
      .catch((reason: unknown) => showError(reason, { instanceId: instance }));
  }, [client, id, instance, showError]);
  const forget = useCallback(() => {
    setError(null);
    if (id !== null) setHidden(id);
  }, [id]);

  return useMemo(
    () => ({
      authorization,
      isUnnamed,
      isOwn,
      isRunning,
      isStarting,
      error,
      start,
      submitCode,
      openPage,
      cancel,
      forget,
    }),
    [
      authorization,
      isUnnamed,
      isOwn,
      isRunning,
      isStarting,
      error,
      start,
      submitCode,
      openPage,
      cancel,
      forget,
    ],
  );
}
