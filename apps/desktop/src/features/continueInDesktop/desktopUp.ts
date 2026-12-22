// Getting the account's Claude Desktop up for a conversation, the way its own button does: that
// starts the account and installs Claude Desktop where it must.
import type { DesktopStatuses } from '@/features/accounts/desktop/desktopStatuses';
import { desktopIsPreparing } from '@/features/accounts/desktop/desktopText';
import { type DesktopAppBridge, isOpenElsewhere } from '@/ipc/desktopApp';
import { toApiError } from '@/ipc/errors';
import type { ApiError, InstanceId } from '@/ipc/types';

/** The last one is still quitting, which takes it a few seconds: asked again meanwhile. */
const RETRY_MS = 1500;
const RETRY_LIMIT_MS = 30_000;

export type Up =
  | { kind: 'up' }
  | { kind: 'failed'; error: ApiError }
  /** It went away again before its windows came up. */
  | { kind: 'closed' }
  /** The person gave up: here, or by leaving it to the Claude Manager that shows it. */
  | { kind: 'left' };

function isStillClosing(error: ApiError): boolean {
  return error.code === 'busy' && !isOpenElsewhere(error);
}

/** Resolves once Claude Desktop's windows are up, or won't come up. */
export function bringUp(
  bridge: DesktopAppBridge,
  statuses: DesktopStatuses,
  instance: InstanceId,
  signal: AbortSignal,
): Promise<Up> {
  return new Promise((resolve) => {
    const retryUntil = Date.now() + RETRY_LIMIT_MS;
    let isUnderWay = desktopIsPreparing(statuses.get(instance));
    let isElsewhere = false;
    let isOver = false;
    let retry: number | undefined;
    const end = (up: Up) => {
      isOver = true;
      window.clearTimeout(retry);
      unhear();
      signal.removeEventListener('abort', leave);
      resolve(up);
    };
    const leave = () => end({ kind: 'left' });
    const fail = (error: ApiError) => {
      // The app asks about taking it over; declined there, the shell says that it closed.
      if (isOpenElsewhere(error)) isElsewhere = true;
      else end({ kind: 'failed', error });
    };
    const unhear = statuses.hear((status) => {
      if (status.instance !== instance) return;
      if (status.phase === 'running') end({ kind: 'up' });
      else if (status.phase === 'failed') fail(toApiError(status.error));
      else if (status.phase === 'closed') {
        if (isElsewhere) leave();
        else if (isUnderWay) end({ kind: 'closed' });
      } else {
        isElsewhere = false;
        isUnderWay = true;
      }
    });
    signal.addEventListener('abort', leave);
    const openAgain = (orElse: () => void) => {
      if (Date.now() >= retryUntil) return orElse();
      retry = window.setTimeout(() => {
        if (!isUnderWay && !isElsewhere) void open();
      }, RETRY_MS);
    };
    const open = async () => {
      try {
        await bridge.open(instance);
        if (isOver) return;
        if (statuses.get(instance)?.phase === 'running') end({ kind: 'up' });
        // On a Mac one that still quits may take the call, and opens nothing.
        else if (!isUnderWay) openAgain(() => end({ kind: 'closed' }));
      } catch (thrown) {
        const error = toApiError(thrown);
        if (isOver) return;
        if (isStillClosing(error)) openAgain(() => fail(error));
        else fail(error);
      }
    };
    if (signal.aborted) leave();
    else if (!isUnderWay) {
      statuses.forgetFailure(instance);
      void open();
    }
  });
}
