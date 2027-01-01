import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useDaemonMutation } from '@/ipc/mutations';
import type { InstanceId } from '@/ipc/types';
import { AGY } from './agyModel';

/** The ways out of what Google, or a key, keeps an account's Antigravity from. */
export function useAgyWaysOut(instance: InstanceId | undefined) {
  const client = useDaemon();
  const showError = useErrorToast();
  const tryAgain = useDaemonMutation('provider.tryAgain', {
    onError: (reason, { instance: id }) => showError(reason, { instanceId: id }),
  });
  return {
    /** Has the background service forget what went wrong, so that conversations go on. */
    tryAgain: () => {
      if (instance) tryAgain.mutate({ instance, provider: AGY });
    },
    isTrying: tryAgain.isPending,
    /** In the account's own Chrome, where whoever it is about is signed in. */
    openAppeal: (url: string) => {
      if (!instance) return;
      client
        .call('browser.open', { instance, url })
        .catch((reason: unknown) => showError(reason, { instanceId: instance }));
    },
  };
}
