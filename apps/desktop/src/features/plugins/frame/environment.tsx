import { createContext, type ReactNode, useContext, useMemo } from 'react';
import type { DaemonClient } from '@/ipc/client';
import { useDaemon } from '@/ipc/DaemonProvider';
import { frameUrl } from './shell';

// Where a plugin frame gets its address, sends its page's messages, and hears its plugin's: the
// daemon in the main window, the shell's own feed in a plugin's window. The plugin and page are
// always the frame's own, fixed when it was made.

export interface PluginFrameEnvironment {
  frameUrl(slug: string, entry: string): Promise<string>;
  /** `plugin.uiCall`. */
  call(plugin: string, page: string, json: string): Promise<void>;
  /** `plugin.uiMessage` events for this plugin and page. */
  onMessage(plugin: string, page: string, listener: (json: string) => void): () => void;
}

const FrameEnvironment = createContext<PluginFrameEnvironment | null>(null);

export function usePluginFrameEnvironment(): PluginFrameEnvironment {
  const environment = useContext(FrameEnvironment);
  if (!environment) throw new Error('plugin frames need a PluginFrameEnvironment');
  return environment;
}

export function PluginFrameEnvironmentProvider({
  value,
  children,
}: {
  value: PluginFrameEnvironment;
  children: ReactNode;
}) {
  return <FrameEnvironment.Provider value={value}>{children}</FrameEnvironment.Provider>;
}

export function daemonFrameEnvironment(client: DaemonClient): PluginFrameEnvironment {
  return {
    frameUrl,
    call: async (plugin, page, json) => {
      await client.call('plugin.uiCall', { plugin, page, json });
    },
    onMessage: (plugin, page, listener) =>
      client.subscribe((event) => {
        if (
          event.event === 'plugin.uiMessage' &&
          event.data.plugin === plugin &&
          event.data.page === page
        ) {
          listener(event.data.json);
        }
      }),
  };
}

/** The main window's plugin frames, through the daemon. */
export function MainWindowPluginFrames({ children }: { children: ReactNode }) {
  const client = useDaemon();
  const value = useMemo(() => daemonFrameEnvironment(client), [client]);
  return <FrameEnvironment.Provider value={value}>{children}</FrameEnvironment.Provider>;
}
