import { useEffect, useRef } from 'react';
import { useOpenWebLink } from '@/features/accounts/browser/webLinks';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { useInstances } from '@/ipc/queries';
import { installChatHosting, saveHeldChats } from './chatHosting';
import { applyChatHostEvent } from './chatHosts';
import { restoreHeldTabs } from './hostRestore';
import { keepTabRecords } from './tabRecordSync';
import type { SessionTarget } from './terminalRegistry';
import { useCopyFromLinux } from './useCopyFromLinux';

/**
 * The window's side of the chat tabs the background service holds: puts them back each time it
 * connects, follows what it says about their hosts, keeps their records current, and saves what
 * waits before the app quits.
 */
export function useHeldTabs(): void {
  const client = useDaemon();
  const host = useHost();
  const copyFromLinux = useCopyFromLinux();
  const openWebLink = useOpenWebLink();
  const imageError = useErrorToast();
  const { data: instances } = useInstances();
  const latest = useRef({ instances, copyFromLinux, imageError });
  latest.current = { instances, copyFromLinux, imageError };
  const hasInstances = instances !== undefined;
  const { appVersion } = host;

  // First: a tab put back or started from here on finds the chat view joined to its host.
  useEffect(() => installChatHosting(client, appVersion), [client, appVersion]);
  useEffect(() => client.subscribe(applyChatHostEvent), [client]);
  useEffect(() => keepTabRecords(), []);

  useEffect(() => {
    const flush = () => void saveHeldChats();
    window.addEventListener('pagehide', flush);
    const stopQuit = host.onQuitRequested(flush);
    return () => {
      window.removeEventListener('pagehide', flush);
      stopQuit();
    };
  }, [host]);

  useEffect(() => {
    if (!hasInstances) return;
    const targetFor = (instance: string): SessionTarget => ({
      client,
      instance,
      appVersion: host.appVersion,
      openLink: (url) => openWebLink(url, instance),
      copyText: (text) => void host.copyText(text),
      copyFromLinux: (text) => latest.current.copyFromLinux(text),
      imageError: (error) => latest.current.imageError(error),
    });
    const restore = () =>
      void restoreHeldTabs({
        client,
        appVersion: host.appVersion,
        instances: latest.current.instances ?? [],
        targetFor,
      });
    if (client.connectionState() === 'connected') restore();
    return client.onConnectionChange((state) => {
      if (state === 'connected') restore();
    });
  }, [client, host, hasInstances, openWebLink]);
}
