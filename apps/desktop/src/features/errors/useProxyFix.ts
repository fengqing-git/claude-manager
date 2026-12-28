import { useCallback } from 'react';
import type { ApiError, InstanceId } from '@/ipc/types';
import type { ToastMessage } from '@/ui/Toast';
import { needsProxyEdit } from './errorActions';
import { useErrorActionResolver } from './useErrorActions';

/** A button, as a toast takes it. */
export type ProxyFix = NonNullable<ToastMessage['action']>;

/** What mends `error`, where that is changing the account's proxy. */
export type FixProxy = (error: ApiError, instance: InstanceId) => ProxyFix | undefined;

/**
 * For places that say in their own way, with their own buttons, why an account did not come up:
 * trying again helps none whose proxy has to be entered again. Those who show an ErrorNotice have
 * the button already.
 */
export function useProxyFix(): FixProxy {
  const resolve = useErrorActionResolver();
  return useCallback(
    (error, instanceId) => {
      if (!needsProxyEdit(error)) return undefined;
      const edit = resolve(error, { instanceId }).find(({ id }) => id === 'editProxy');
      return edit && { label: edit.label, onAction: edit.onPress };
    },
    [resolve],
  );
}
