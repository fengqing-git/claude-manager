import type { DesktopAppBridge } from '@/ipc/desktopApp';
import { toApiError } from '@/ipc/errors';
import type { InstanceId } from '@/ipc/types';
import type { DesktopStatuses } from './desktopStatuses';

/**
 * Opens the account's Claude Desktop, or brings its windows forward. A failure shows under the
 * account; once its windows are up, the row has nothing to show it on, so `report` says it.
 */
export async function openDesktop(
  bridge: DesktopAppBridge,
  store: DesktopStatuses,
  instance: InstanceId,
  report: (error: unknown) => void,
): Promise<void> {
  if (store.get(instance)?.phase !== 'running') store.forgetFailure(instance);
  try {
    await bridge.open(instance);
  } catch (error) {
    if (store.get(instance)?.phase === 'running') report(error);
    else store.fail(instance, toApiError(error));
  }
}
