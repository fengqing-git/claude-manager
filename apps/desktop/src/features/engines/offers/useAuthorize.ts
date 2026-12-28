import { useQueryClient } from '@tanstack/react-query';
import { useCallback, useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { useProxyFix } from '@/features/errors/useProxyFix';
import { useInstances } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { ClaudeEngine, EngineAuthorization, InstanceId } from '@/ipc/types';
import { usePageActive } from '@/lib/pageVisibility';
import { showToast } from '@/ui/Toast';
import { isOver, latestOf, useAuthorizations } from '../authorizations';
import { useInPlace } from './inPlace';
import { outcomeToast } from './outcomeToast';

interface Asked {
  instance: InstanceId;
  engine: ClaudeEngine;
  /** Only the official page knows as whom (`EngineSignInRequest`). */
  isUnnamed: boolean;
}

interface Followed {
  asked: Asked;
  /** The authorizations that are no news: over before it was asked for, or told in place. */
  past: Set<string>;
  /** It showed on the page, so one that does not any more was closed. */
  hasOpened: boolean;
}

/** Two sentences, an address in one of them, take a while to read. */
const SHOWN_MS = 12_000;

/**
 * Authorizes in the sheet, and follows it to its end, as it goes on when the sheet is closed. Once
 * nothing on the page shows it and the window is in front (whoever agreed on the page in the
 * browser comes back from there) it says that it went well, or what went wrong unless that was
 * told in place.
 */
export function useAuthorize(): (asked: Asked) => void {
  const { t } = useTranslation();
  const cache = useQueryClient();
  const { open } = useDialogs();
  const { data: instances } = useInstances();
  const authorizations = useAuthorizations();
  const { signIns } = useInPlace();
  const isActive = usePageActive();
  const fixOf = useProxyFix();
  const followed = useRef(new Map<InstanceId, Followed>());

  const authorize = useCallback(
    (asked: Asked) => {
      const { instance, engine, isUnnamed } = asked;
      const known = cache.getQueryData<EngineAuthorization[]>(queryKeys.authorizations) ?? [];
      // The sheet takes up one that runs already.
      const past = new Set(known.filter(({ state }) => isOver(state)).map(({ id }) => id));
      followed.current.set(instance, { asked, past, hasOpened: false });
      open({ kind: 'engineSignIn', instanceId: instance, engine, isUnnamed });
    },
    [cache, open],
  );

  useEffect(() => {
    const goesOn = (one: Followed): boolean => {
      const { instance, engine } = one.asked;
      const view = instances?.find((each) => each.instance.id === instance);
      if (!view) return false;
      const isInPlace = signIns.includes(instance);
      if (isInPlace) one.hasOpened = true;
      const latest = latestOf(
        authorizations.filter(({ id }) => !one.past.has(id)),
        instance,
        engine,
      );
      if (!one.hasOpened || (latest && !isOver(latest.state))) return true;
      if (isInPlace) {
        // What went wrong is told there, and another may start from there.
        if (latest && latest.state.kind !== 'done') one.past.add(latest.id);
        return true;
      }
      // None started, or it was told how the last one ended.
      if (!latest) return false;
      const again = () => authorize(one.asked);
      const message = outcomeToast(t, view, engine, latest.state, again, fixOf);
      if (message && !isActive) return true;
      if (message) showToast(message, { timeout: SHOWN_MS });
      return false;
    };
    for (const one of followed.current.values()) {
      if (!goesOn(one)) followed.current.delete(one.asked.instance);
    }
  }, [instances, authorizations, signIns, isActive, authorize, fixOf, t]);

  return authorize;
}
