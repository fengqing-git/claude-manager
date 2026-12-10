import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { PairedPhone, RemoteStatus, UpdatePairedPhone } from '@/ipc/types';
import { PHONE_SWITCHES, type PhoneSwitch, withSwitch } from './switchRules';
import { remoteKeys, writePhone } from './useRemoteStatus';

export type { PhoneSwitch } from './switchRules';

/** Every change to a phone shares this key, so answers can tell whether another is on its way. */
const PHONE_CHANGE = ['remote.phoneSet'] as const;

function switchChange(phone: PairedPhone, key: PhoneSwitch, isOn: boolean): UpdatePairedPhone {
  const change: UpdatePairedPhone = { phone: phone.id };
  change[key] = isOn;
  return change;
}

/** As the daemon will have it: what builds on a switch turned off goes off with it. */
function switched(phone: PairedPhone, change: UpdatePairedPhone): PairedPhone {
  let next = phone;
  for (const key of PHONE_SWITCHES) {
    const value = change[key];
    if (value !== undefined) next = withSwitch(next, key, value);
  }
  return next;
}

/**
 * Turning something off shows at once and goes back when the daemon refuses. Turning it on, the
 * phone remote switch or any of a phone's, waits for the system's verification: it moves only
 * once the daemon says it did, and whoever asked shows what went wrong.
 */
export function useRemoteActions() {
  const client = useDaemon();
  const cache = useQueryClient();
  const showError = useErrorToast();

  const enable = useMutation<RemoteStatus, Error, void>({
    mutationKey: ['remote.setEnabled'],
    mutationFn: () => client.call('remote.setEnabled', { enabled: true }),
    onSuccess: (status) => cache.setQueryData(remoteKeys.status, status),
  });

  const disable = useMutation<RemoteStatus, Error, void, { previous?: RemoteStatus }>({
    mutationKey: ['remote.setEnabled'],
    mutationFn: () => client.call('remote.setEnabled', { enabled: false }),
    async onMutate() {
      await cache.cancelQueries({ queryKey: remoteKeys.status, exact: true });
      const previous = cache.getQueryData<RemoteStatus>(remoteKeys.status);
      cache.setQueryData<RemoteStatus>(
        remoteKeys.status,
        (status) => status && { ...status, isEnabled: false },
      );
      return { previous };
    },
    onSuccess: (status) => cache.setQueryData(remoteKeys.status, status),
    onError(error, _variables, context) {
      if (context?.previous) cache.setQueryData(remoteKeys.status, context.previous);
      showError(error);
    },
  });

  const reconnect = useMutation<null, Error, void>({
    mutationKey: ['remote.reconnect'],
    mutationFn: () => client.call('remote.reconnect', null),
    onError: (error) => showError(error),
  });

  const othersPending = (phone: string) =>
    cache.isMutating({
      mutationKey: PHONE_CHANGE,
      predicate: (mutation) =>
        (mutation.state.variables as UpdatePairedPhone | undefined)?.phone === phone,
    });

  const turnOff = useMutation<PairedPhone, Error, UpdatePairedPhone, { previous?: PairedPhone }>({
    mutationKey: PHONE_CHANGE,
    mutationFn: (change) => client.call('remote.phoneSet', change),
    async onMutate(change) {
      await cache.cancelQueries({ queryKey: remoteKeys.status, exact: true });
      const previous = cache
        .getQueryData<RemoteStatus>(remoteKeys.status)
        ?.phones.find((phone) => phone.id === change.phone);
      if (previous) writePhone(cache, switched(previous, change));
      return { previous };
    },
    onSuccess(phone) {
      // A later change of the same phone still on its way would flicker back; its answer wins.
      if (othersPending(phone.id) <= 1) writePhone(cache, phone);
    },
    onError(error, change, context) {
      if (context?.previous && othersPending(change.phone) <= 1) {
        writePhone(cache, context.previous);
      }
      showError(error);
    },
  });

  const turnOn = useMutation<PairedPhone, Error, UpdatePairedPhone>({
    mutationKey: PHONE_CHANGE,
    mutationFn: (change) => client.call('remote.phoneSet', change),
    onSuccess({ isUnverified: _onlyInTheAnswer, ...phone }) {
      if (othersPending(phone.id) <= 1) writePhone(cache, phone);
    },
  });

  return {
    /** Resolves with the status as the daemon answered, once the system verified the person. */
    enable: () => enable.mutateAsync(),
    disable: () => disable.mutate(),
    reconnect,
    /** Resolves with the phone as the daemon answered, `isUnverified` included. */
    turnOn: (phone: PairedPhone, key: PhoneSwitch) =>
      turnOn.mutateAsync(switchChange(phone, key, true)),
    turnOff: (phone: PairedPhone, key: PhoneSwitch) =>
      turnOff.mutate(switchChange(phone, key, false)),
    grantFullAccess: (phone: PairedPhone) =>
      turnOn.mutateAsync(switchChange(phone, 'canUseFullAccess', true)),
    grantTerminal: (phone: PairedPhone) =>
      turnOn.mutateAsync(switchChange(phone, 'canUseTerminal', true)),
  };
}
