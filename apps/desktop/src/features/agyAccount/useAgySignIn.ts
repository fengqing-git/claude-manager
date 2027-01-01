import { type QueryClient, useQueryClient } from '@tanstack/react-query';
import { useCallback, useMemo, useRef, useState } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useInstanceById } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type {
  ApiError,
  InstanceId,
  InstanceView,
  ProviderSignInStep,
  ProviderStatus,
} from '@/ipc/types';
import { AGY, agyStage, agyStatusOf, isSignedIn } from './agyModel';

/** On Google's page, which goes back by itself, or with the code it shows. */
export type GoogleWay = 'browser' | 'code';

export interface AgySignInFlow {
  way: GoogleWay;
  /** Where signing in with a Google account stands while it runs; null while none does. */
  step: ProviderSignInStep | null;
  /** Why the last one came to nothing, until it is put aside or tried again. */
  error: ApiError | null;
  /**
   * The last one is gone without an end, and nobody called it off here: that was in another
   * window, or the account or the background service stopped.
   */
  isStopped: boolean;
  /** A key is on its way into the sandbox, from here or from another window. */
  isSavingKey: boolean;
  start: (way: GoogleWay) => void;
  /** Opens the page again, in the account's Chrome. */
  openPage: () => void;
  submitCode: (code: string) => Promise<void>;
  /**
   * Has a key stored. It is passed on and kept nowhere: what became of it comes back, the reason
   * it was not stored or null.
   */
  saveKey: (key: string, baseUrl: string | null) => Promise<ApiError | null>;
  /** Calls it off, or puts a failed one aside. */
  cancel: () => void;
}

const STARTING: ProviderSignInStep = { kind: 'starting', isPreparingBrowser: false };

const viewIn = (queryClient: QueryClient, id: InstanceId) =>
  queryClient
    .getQueryData<InstanceView[]>(queryKeys.instances)
    ?.find((view) => view.instance.id === id);

const signedInAs = (view: InstanceView | undefined) =>
  view ? JSON.stringify(agyStatusOf(view).signIn) : '';

/** An answer goes in where no event came since it was asked for: those are never older. */
export function keepAnswer(
  queryClient: QueryClient,
  before: InstanceView | undefined,
  answer: ProviderStatus,
): void {
  queryClient.setQueryData<InstanceView[]>(queryKeys.instances, (list) =>
    list?.map((view) => {
      if (view.instance.id !== before?.instance.id || view.status !== before.status) return view;
      const { providers = [] } = view.status;
      const others = providers.filter(({ provider }) => provider !== answer.provider);
      const status = { ...view.status, providers: [...others, answer] };
      return { ...view, status };
    }),
  );
}

/**
 * Signing an account's Antigravity in. The background service holds how it goes, so wherever it
 * shows it is the same one, also after the window was closed over it.
 */
export function useAgySignIn(view: InstanceView): AgySignInFlow {
  const client = useDaemon();
  const queryClient = useQueryClient();
  const showError = useErrorToast();
  const { id } = view.instance;
  // An answer is in the list a moment before `view` is handed down anew: until then the sign-in
  // before it would show again.
  const latest = useInstanceById(id) ?? view;
  const known = agyStatusOf(latest).signingIn;
  const held = known?.way === 'apiKey' ? undefined : known;
  /** The way just asked for, until the service answers. */
  const [asked, setAsked] = useState<GoogleWay | null>(null);
  const [isSaving, setSaving] = useState(false);
  const request = useRef<{ isCalledOff: boolean } | null>(null);
  const [lastWay, setLastWay] = useState<GoogleWay>('browser');
  /** The request itself was refused, with whom it was signed in as then. */
  const [refused, setRefused] = useState<{ error: ApiError; before: string } | null>(null);
  /** When the one called off had started: out of sight before the service says so. */
  const [calledOff, setCalledOff] = useState<string | null>(null);

  // The way it was to go on from may still have come to a good end.
  if (refused && isSignedIn(agyStage(latest)) && refused.before !== signedInAs(latest)) {
    setRefused(null);
  }
  const signingIn = held && held.startedAt !== calledOff ? held : undefined;
  const failed = signingIn?.step.kind === 'failed' ? signingIn.step.error : null;
  const step = asked ? STARTING : signingIn && !failed ? signingIn.step : null;
  const error = asked ? null : (refused?.error ?? failed);
  const heldWay = signingIn && (signingIn.way === 'code' ? 'code' : 'browser');
  const way = asked ?? heldWay ?? lastWay;
  /** When the last one the service spoke of had started. */
  const seen = useRef<string | null>(null);
  if (asked) seen.current = null;
  else if (held) seen.current = held.startedAt;
  const isStopped =
    seen.current !== null && seen.current !== calledOff && !held && !isSignedIn(agyStage(latest));
  const isSavingKey = isSaving || (known?.way === 'apiKey' && known.step.kind !== 'failed');

  const callOff = useCallback(
    (startedAt: string) => {
      setCalledOff(startedAt);
      client
        .call('provider.cancelSignIn', { instance: id, provider: AGY })
        .catch((reason: unknown) => {
          setCalledOff(null);
          showError(reason, { instanceId: id });
        });
    },
    [client, id, showError],
  );
  const start = useCallback(
    (next: GoogleWay) => {
      const mine = { isCalledOff: false };
      request.current = mine;
      const before = viewIn(queryClient, id);
      setAsked(next);
      setLastWay(next);
      setRefused(null);
      client
        .call('provider.signIn', { instance: id, provider: AGY, way: { kind: next } })
        .then((status) => {
          keepAnswer(queryClient, before, status);
          // Not once another was asked for: it would be that one which is called off.
          const isLast = request.current === mine;
          if (mine.isCalledOff && isLast && status.signingIn) callOff(status.signingIn.startedAt);
        })
        .catch((reason: unknown) => {
          if (mine.isCalledOff) return;
          setRefused({ error: toApiError(reason), before: signedInAs(viewIn(queryClient, id)) });
        })
        .finally(() => {
          if (request.current !== mine) return;
          request.current = null;
          setAsked(null);
        });
    },
    [client, queryClient, id, callOff],
  );
  const openPage = useCallback(() => {
    client
      .call('provider.openSignInPage', { instance: id, provider: AGY })
      .catch((reason: unknown) => showError(reason, { instanceId: id }));
  }, [client, id, showError]);
  const submitCode = useCallback(
    (code: string) => {
      const before = viewIn(queryClient, id);
      return client
        .call('provider.submitCode', { instance: id, provider: AGY, code })
        .then((status) => keepAnswer(queryClient, before, status))
        .catch((reason: unknown) => showError(reason, { instanceId: id }));
    },
    [client, queryClient, id, showError],
  );
  const saveKey = useCallback(
    async (key: string, baseUrl: string | null) => {
      const before = viewIn(queryClient, id);
      setSaving(true);
      setRefused(null);
      try {
        // Not a mutation: those keep what they were called with.
        const status = await client.call('provider.signIn', {
          instance: id,
          provider: AGY,
          way: { kind: 'apiKey', key, ...(baseUrl === null ? {} : { baseUrl }) },
        });
        keepAnswer(queryClient, before, status);
        return null;
      } catch (reason) {
        return toApiError(reason);
      } finally {
        setSaving(false);
      }
    },
    [client, queryClient, id],
  );
  const startedAt = held?.startedAt ?? null;
  const cancel = useCallback(() => {
    setRefused(null);
    if (request.current) {
      request.current.isCalledOff = true;
      setAsked(null);
    } else if (startedAt !== null) callOff(startedAt);
  }, [startedAt, callOff]);

  return useMemo(
    () => ({
      way,
      step,
      error,
      isStopped,
      isSavingKey,
      start,
      openPage,
      submitCode,
      saveKey,
      cancel,
    }),
    [way, step, error, isStopped, isSavingKey, start, openPage, submitCode, saveKey, cancel],
  );
}
