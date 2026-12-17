import { Channel, invoke } from '@tauri-apps/api/core';
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
import { DaemonError, toApiError } from '@/ipc/errors';
import {
  type FeedMessage,
  type FloatingControls,
  type PluginWindowSource,
  pageOfLabel,
} from './feed';

async function command<T>(name: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(name, args);
  } catch (error) {
    throw new DaemonError(toApiError(error));
  }
}

const floating: FloatingControls = {
  ready: () => void command<void>('plugin_window_ready').catch(() => {}),
  drag: () => void command<void>('plugin_window_drag').catch(() => {}),
  close: () => void command<void>('plugin_window_close').catch(() => {}),
};

/** A plugin window in the app: the shell's feed and its window commands, nothing else. */
export function tauriWindowSource(): PluginWindowSource {
  const page = pageOfLabel(getCurrentWebviewWindow().label);
  return {
    page,
    floating: page?.isFloating ? floating : null,
    start(listener) {
      let isListening = true;
      const channel = new Channel<FeedMessage>((message) => {
        if (isListening) listener(message);
      });
      command<void>('plugin_window_feed', { channel }).catch((error: unknown) => {
        console.error('plugin window: no feed from the shell', error);
        if (isListening) listener({ kind: 'connection', connected: false });
      });
      return () => {
        isListening = false;
      };
    },
    call: (json) => command<void>('plugin_window_call', { json }),
    endGrant: (grant) => command<void>('plugin_window_end_grant', { grant }),
    frameUrl: (slug, entry) => command<string>('plugin_frame_url', { slug, entry }),
  };
}
