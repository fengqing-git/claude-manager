import { Channel, invoke } from '@tauri-apps/api/core';
import { DaemonError, toApiError } from '@/ipc/errors';
import type { NoticeShell, ShellMessage } from './shell';

async function command<T>(name: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(name, args);
  } catch (error) {
    throw new DaemonError(toApiError(error));
  }
}

const quietly = (name: string, args: Record<string, unknown>) => {
  command<void>(name, args).catch((error: unknown) => console.error(`${name} failed`, error));
};

/** The notice window in the app. */
export const tauriShell: NoticeShell = {
  start(listener) {
    let isListening = true;
    const channel = new Channel<ShellMessage>((message) => {
      if (isListening) listener(message);
    });
    quietly('notice_window_feed', { channel });
    return () => {
      isListening = false;
    };
  },
  layout: (cards) => quietly('notice_window_layout', { cards }),
  keyboard: (wanted) => quietly('notice_window_keyboard', { wanted }),
  open: (place) => command<void>('notice_window_open', { place }),
  call: (method, params) => command('notice_window_call', { method, params }),
};
