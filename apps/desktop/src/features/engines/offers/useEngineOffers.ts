import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogOpen } from '@/features/claudeChat/kit/useDialogOpen';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useInstances } from '@/ipc/queries';
import type { InstanceId } from '@/ipc/types';
import { amendToast, showToast, type ToastMessage, toastQueue } from '@/ui/Toast';
import { isOver, useAuthorizations } from '../authorizations';
import { useInPlace } from './inPlace';
import { closeOffer, reopenOffer, useOpenOffers } from './openOffers';
import { useAuthorize } from './useAuthorize';

/** A breath before each: none comes that is about to go again, nor right after another. */
const PAUSE_MS = 500;

/**
 * Somebody signed in to an account's Claude Desktop, and the account's conversations may use that
 * sign-in too once a person agrees on the official page: a word asks whether they are to, until
 * somebody answers or the daemon asks no more. As it takes its place for as long as that, there is
 * one at a time, and the next waits its turn. It keeps clear of dialogs, whose buttons it could
 * cover: none comes while one is open, and the one there is steps out of sight meanwhile.
 */
export function useEngineOffers(): void {
  const { t } = useTranslation();
  const client = useDaemon();
  const cache = useQueryClient();
  const showError = useErrorToast();
  const authorize = useAuthorize();
  const { data: instances } = useInstances();
  const offers = useOpenOffers();
  const { asks, signIns } = useInPlace();
  const authorizations = useAuthorizations();
  const isDialogOpen = useDialogOpen();
  // A window that shows another computer asks nothing: the answer is for the people there.
  const isLinked = useLinkedWindow() !== null;
  const [shown, setShown] = useState<{ instance: InstanceId; key: string } | null>(null);
  const latest = useRef({ client, showError, shown });
  latest.current = { client, showError, shown };

  const nameOf = (instance: InstanceId) =>
    instances?.find((view) => view.instance.id === instance)?.instance.name;
  // Agreeing would call off one that runs, on screen or not.
  const isSigningIn = (instance: InstanceId) =>
    authorizations.some((each) => each.instance === instance && !isOver(each.state));
  // None while somebody signs in, nor about an account whose conversation asks the same itself.
  const waiting = offers.filter(
    ({ instance }) =>
      !isLinked &&
      signIns.length === 0 &&
      !asks.includes(instance) &&
      !isSigningIn(instance) &&
      nameOf(instance) !== undefined,
  );
  // The one on screen keeps its place, whoever else comes; after it, as this window heard of them.
  const offer = waiting.find(({ instance }) => instance === shown?.instance) ?? waiting[0];
  const name = offer && nameOf(offer.instance);

  const message = useMemo<ToastMessage | null>(() => {
    if (!offer) return null;
    const { instance, engine, email } = offer;
    const onDecline = () => {
      closeOffer(cache, instance);
      latest.current.client
        .call('engine.declineOffer', { instance, ...(email ? { email } : {}) })
        .catch((error: unknown) => {
          reopenOffer(cache, offer);
          latest.current.showError(error, { instanceId: instance });
        });
    };
    // The daemon asks no more once it has started; until then nothing is answered.
    const onAuthorize = () => authorize({ instance, engine, isUnnamed: !email });
    return {
      title: email ? t('engine.offer.named', { email }) : t('engine.offer.unnamed'),
      description: t(email ? 'engine.offer.namedBody' : 'engine.offer.unnamedBody', { name }),
      decline: { label: t('engine.offer.later'), onAction: onDecline },
      action: { label: t('engine.action.authorize'), onAction: onAuthorize },
    };
  }, [offer, name, authorize, cache, t]);

  useEffect(() => {
    if (shown) {
      if (message && offer?.instance === shown.instance) {
        amendToast(shown.key, { ...message, isAside: isDialogOpen });
      } else toastQueue.close(shown.key);
      return;
    }
    if (!message || !offer || isDialogOpen) return;
    const { instance } = offer;
    const timer = setTimeout(() => {
      const key = showToast(message, {
        onClose: () => {
          setShown((now) => (now?.key === key ? null : now));
        },
      });
      setShown({ instance, key });
    }, PAUSE_MS);
    return () => clearTimeout(timer);
  }, [offer, message, shown, isDialogOpen]);

  useEffect(
    () => () => {
      if (latest.current.shown) toastQueue.close(latest.current.shown.key);
    },
    [],
  );
}
