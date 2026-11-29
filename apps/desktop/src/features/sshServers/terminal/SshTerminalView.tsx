import { useEffect, useLayoutEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import styles from '@/features/terminal/TerminalView.module.css';
import { subscribeTerminalFocus } from '@/features/terminal/terminalFocus';
import {
  configureTerminal,
  connectTerminal,
  fitTerminal,
  focusTerminal,
  mountTerminal,
  type SessionTarget,
  unmountTerminal,
} from '@/features/terminal/terminalRegistry';
import { useTerminalConfig } from '@/features/terminal/useTerminalConfig';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { type SshTerminalTab, useSshTerminalStore } from './sshTerminalStore';

const FIT_DEBOUNCE_MS = 50;

/** The session target of an SSH tab: its phase lives in the SSH tab store. */
export function useSshSessionTarget(): SessionTarget {
  const client = useDaemon();
  const host = useHost();
  return {
    client,
    instance: '',
    appVersion: host.appVersion,
    openLink: (url) => void host.openExternal(url),
    copyText: (text) => void host.copyText(text),
    // A server's programs have no way to this computer's clipboard.
    copyFromLinux: () => {},
    updateTab: (tabId, patch) => useSshTerminalStore.getState().updateTab(tabId, patch),
  };
}

/** One SSH tab's terminal: the same terminal as an account's, kept alive while hidden. */
export function SshTerminalView({ tab }: { tab: SshTerminalTab }) {
  const { t } = useTranslation();
  const container = useRef<HTMLDivElement>(null);
  const target = useSshSessionTarget();
  const latestTarget = useRef(target);
  latestTarget.current = target;
  const config = useTerminalConfig();
  const latestConfig = useRef(config);
  latestConfig.current = config;

  useLayoutEffect(() => {
    const element = container.current;
    if (!element) return;
    mountTerminal(tab.id, element, latestConfig.current);
    const stopFocus = subscribeTerminalFocus(
      tab.id,
      element,
      () => focusTerminal(tab.id),
      () => useSshTerminalStore.getState().active === tab.id,
    );
    // Only a new tab connects on its own; an ended one waits for 「重新開啟」.
    if (useSshTerminalStore.getState().tabs[tab.id]?.phase === 'connecting') {
      connectTerminal(tab.id, latestTarget.current, { kind: 'ssh', server: tab.server });
    }
    return () => {
      stopFocus();
      unmountTerminal(tab.id);
    };
  }, [tab.id, tab.server]);

  useEffect(() => {
    configureTerminal(tab.id, config);
    fitTerminal(tab.id);
  }, [tab.id, config]);

  useEffect(() => {
    const element = container.current;
    if (!element) return;
    let timer = 0;
    const observer = new ResizeObserver(() => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => fitTerminal(tab.id), FIT_DEBOUNCE_MS);
    });
    observer.observe(element);
    return () => {
      window.clearTimeout(timer);
      observer.disconnect();
    };
  }, [tab.id]);

  return (
    <section
      ref={container}
      className={styles.terminal}
      style={{ background: config.background }}
      aria-label={t('terminal.region')}
      data-focus-managed
    />
  );
}
