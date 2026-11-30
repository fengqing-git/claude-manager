import { useEffect, useLayoutEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import terminalStyles from '@/features/terminal/TerminalView.module.css';
import { entries } from '@/features/terminal/terminalEntries';
import {
  configureTerminal,
  disposeTerminal,
  fitTerminal,
  focusTerminal,
  mountTerminal,
  reattachTerminal,
  type SessionTarget,
  terminalSizeOf,
} from '@/features/terminal/terminalRegistry';
import { useCopyFromLinux } from '@/features/terminal/useCopyFromLinux';
import { useTerminalConfig } from '@/features/terminal/useTerminalConfig';
import type { HeldTerminalSession } from '@/ipc/client';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';

const FIT_DEBOUNCE_MS = 50;

export type LeadTerminalPhase = 'connecting' | 'live' | 'gone';

/** The terminal a goal's 監工 conversation runs in, under a key no tab or chat uses. */
export function leadTerminalKey(goal: string): string {
  return `lead-terminal-${goal}`;
}

/**
 * The window lets go of the terminal and the program goes on: the daemon runs 監工, and only the
 * daemon ends it. A held session's `close` would end it.
 */
function letGo(key: string): void {
  const entry = entries.get(key);
  const session = entry?.session as HeldTerminalSession | null | undefined;
  if (entry && session) {
    session.detach();
    entry.session = null;
  }
  disposeTerminal(key);
}

/**
 * 監工's own terminal, watched live (`chatHost.attach`): what the daemon kept is replayed, then
 * every key typed here goes to its Claude Code. Its size follows this view while it shows.
 */
export function LeadTerminal({
  goal,
  host,
  instance,
  onPhase,
}: {
  goal: string;
  host: string;
  instance: string;
  onPhase: (phase: LeadTerminalPhase) => void;
}) {
  const { t } = useTranslation();
  const container = useRef<HTMLElement>(null);
  const client = useDaemon();
  const appHost = useHost();
  const copyFromLinux = useCopyFromLinux();
  const config = useTerminalConfig();
  const latestConfig = useRef(config);
  latestConfig.current = config;
  const latestPhase = useRef(onPhase);
  latestPhase.current = onPhase;
  const key = leadTerminalKey(goal);

  useLayoutEffect(() => {
    const element = container.current;
    if (!element) return;
    mountTerminal(key, element, latestConfig.current);
    let isGone = false;
    latestPhase.current('connecting');
    const target: SessionTarget = {
      client,
      instance,
      appVersion: appHost.appVersion,
      openLink: (url) => void appHost.openExternal(url),
      copyText: (text) => void appHost.copyText(text),
      copyFromLinux,
    };
    void reattachTerminal(key, target, host).then(() => {
      if (isGone) return;
      const isLive = (entries.get(key)?.session ?? null) !== null;
      latestPhase.current(isLive ? 'live' : 'gone');
      if (isLive && terminalSizeOf(key)) focusTerminal(key);
    });
    return () => {
      isGone = true;
      letGo(key);
    };
  }, [key, host, instance, client, appHost, copyFromLinux]);

  useEffect(() => {
    configureTerminal(key, config);
    fitTerminal(key);
  }, [key, config]);

  useEffect(() => {
    const element = container.current;
    if (!element) return;
    let timer = 0;
    const observer = new ResizeObserver(() => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => fitTerminal(key), FIT_DEBOUNCE_MS);
    });
    observer.observe(element);
    return () => {
      window.clearTimeout(timer);
      observer.disconnect();
    };
  }, [key]);

  return (
    // Esc in the terminal is Claude Code's, never the sheet's.
    <section
      ref={container}
      className={terminalStyles.terminal}
      style={{ background: config.background }}
      aria-label={t('terminal.region')}
      onKeyDown={(event) => {
        if (event.key === 'Escape') event.stopPropagation();
      }}
      data-focus-managed
    />
  );
}
