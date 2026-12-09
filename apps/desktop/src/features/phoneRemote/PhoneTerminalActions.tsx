import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { ChatHostPhone } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { showToast } from '@/ui/Toast';
import { Tooltip } from '@/ui/Tooltip';
import { writePhone } from './useRemoteStatus';

/** How long 「剛從…輸入」 stays after the phone's last key or text. */
export const TYPED_SHOWS_MS = 10_000;

/** The latest of the phones' last keys or texts, if any typed. */
export function lastTyped(phones: readonly ChatHostPhone[]): string | undefined {
  let latest: string | undefined;
  for (const { typedAt } of phones) {
    if (typedAt && (!latest || Date.parse(typedAt) > Date.parse(latest))) latest = typedAt;
  }
  return latest;
}

/**
 * Whether a phone typed within `TYPED_SHOWS_MS` of `typedAt`, its last key or text; it turns
 * false by itself when that runs out.
 */
export function useHasJustTyped(typedAt: string | undefined): boolean {
  const [now, setNow] = useState(Date.now);
  const time = typedAt ? Date.parse(typedAt) : Number.NEGATIVE_INFINITY;
  useEffect(() => {
    const left = time + TYPED_SHOWS_MS - Date.now();
    setNow(Date.now());
    if (left <= 0) return;
    const timer = window.setTimeout(() => setNow(Date.now()), left);
    return () => window.clearTimeout(timer);
  }, [time]);
  return now - time < TYPED_SHOWS_MS;
}

/**
 * 「中斷」 sends the phone away from this terminal, and it may open it again; 「不再允許」 turns
 * its terminal switch off. Each says what it did; their spoken names carry the phone's.
 */
export function PhoneTerminalButtons({ host, phone }: { host: string; phone: ChatHostPhone }) {
  const { t } = useTranslation();
  const client = useDaemon();
  const cache = useQueryClient();
  const showError = useErrorToast();
  const { name } = phone;

  const end = useMutation({
    mutationFn: () => client.call('remote.phoneTerminalEnd', { phone: phone.phone, host }),
    onSuccess: () => showToast({ title: t('chat.phones.ended', { name }) }),
    onError: (error) => showError(error),
  });
  const switchOff = useMutation({
    mutationKey: ['remote.phoneSet'],
    mutationFn: () => client.call('remote.phoneSet', { phone: phone.phone, canUseTerminal: false }),
    onSuccess: (answer) => {
      writePhone(cache, answer);
      showToast({
        title: t('chat.phones.switchedOff', { name }),
        description: t('chat.phones.switchedOffHint'),
      });
    },
    onError: (error) => showError(error),
  });
  const isBusy = end.isPending || switchOff.isPending;

  return (
    <>
      <Tooltip content={t('chat.phones.endHint')}>
        <Button
          size="small"
          aria-label={t('chat.phones.endLabel', { name })}
          isPending={end.isPending}
          isDisabled={isBusy && !end.isPending}
          onPress={() => end.mutate()}
        >
          {t('chat.phones.end')}
        </Button>
      </Tooltip>
      <Tooltip content={t('chat.phones.switchOffHint')}>
        <Button
          size="small"
          tone="danger"
          aria-label={t('chat.phones.switchOffLabel', { name })}
          isPending={switchOff.isPending}
          isDisabled={isBusy && !switchOff.isPending}
          onPress={() => switchOff.mutate()}
        >
          {t('chat.phones.switchOff')}
        </Button>
      </Tooltip>
    </>
  );
}
