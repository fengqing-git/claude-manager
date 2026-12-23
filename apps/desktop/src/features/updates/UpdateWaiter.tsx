import { useEffect } from 'react';
import { settleLastPlace } from '@/app/lastPlace';
import { saveHeldChats } from '@/features/terminal/chatHosting';
import type { HostBridge } from '@/ipc/client';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useUpdateStatus } from '@/ipc/queries';
import { hasQueuedMessages, readChatsInProgress } from './chatsInProgress';
import { IDLE, requireNow, stepWaiting } from './updateWait';
import { currentUpdateWait, setUpdateWait, useUpdateWait } from './updateWaitStore';
import { stepOf } from './useAppUpdate';

/** How often the wait looks at the chats and the clock. */
const TICK_MS = 1000;

/** The wait is over: what waits is saved, then the shell installs, as 「現在更新」 would. */
async function installAfterWait(host: HostBridge, version: string): Promise<void> {
  setUpdateWait({ kind: 'installing', version, stage: null });
  const stopStages = host.onUpdateInstallStage((stage) => {
    const wait = currentUpdateWait();
    if (wait.kind === 'installing') setUpdateWait({ ...wait, stage });
  });
  try {
    await saveHeldChats();
    settleLastPlace();
    // In the app the shell quits before this resolves; it returns only when installing failed.
    await host.installUpdate();
    setUpdateWait(IDLE);
  } catch (error) {
    setUpdateWait({ kind: 'failed', version, error: toApiError(error) });
  } finally {
    stopStages();
  }
}

/**
 * The main window's side of 「這一輪結束後再更新」, mounted once beside the required-update
 * screen as well: follows the turns waited for and installs, or asks again, as `stepWaiting`
 * says. Another version, or none ready any more, ends the wait.
 */
export function UpdateWaiter() {
  const host = useHost();
  const { data: status } = useUpdateStatus();
  const wait = useUpdateWait();
  const ready = stepOf(status) === 'ready' ? (status?.latest?.version ?? null) : null;
  const isRequired = status?.required === true;
  const isWaiting = wait.kind === 'waiting';

  useEffect(() => {
    if (status === undefined || wait.kind === 'idle' || wait.kind === 'installing') return;
    if (wait.version !== ready) setUpdateWait(IDLE);
  }, [status, wait, ready]);

  useEffect(() => {
    if (wait.kind === 'waiting' && isRequired) setUpdateWait(requireNow(wait, Date.now()));
  }, [wait, isRequired]);

  useEffect(() => {
    if (!isWaiting) return;
    const tick = () => {
      const current = currentUpdateWait();
      if (current.kind !== 'waiting') return;
      const step = stepWaiting(current, Date.now(), readChatsInProgress(), hasQueuedMessages);
      if (step.install) void installAfterWait(host, current.version);
      else setUpdateWait(step.wait);
    };
    tick();
    const timer = window.setInterval(tick, TICK_MS);
    return () => window.clearInterval(timer);
  }, [isWaiting, host]);

  return null;
}
