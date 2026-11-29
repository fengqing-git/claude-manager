// The terminal pane of a chat tab on the daemon's engine: the daemon starts `claude` in the tab's
// host itself, and the pane watches that terminal (`chatHost.attach`) once it is there. Its size
// reaches `claude` only while the pane is on screen, and settled (`stage2.md`, 畫面信任): every
// resize leaves the CLI's screen less readable to the daemon. App-engine tabs resize as before.
import { useChatStore } from '@/features/claudeChat/chatStore';
import { isDaemonTab } from '@/features/claudeChat/viewer/engineSwitch';
import { chatHostOf, onHeldHostChange, watchChatHost } from './chatHosts';
import type { Entry } from './terminalEntries';
import { entries } from './terminalEntries';
import type { SessionTarget } from './terminalRegistry';
import { useTerminalStore } from './terminalStore';

/** The daemon starts `claude` once the bridge is ready, which may wait for the account to boot. */
const START_WAIT_MS = 180_000;
const RESIZE_SETTLE_MS = 150;

const waits = new Map<string, () => void>();

/**
 * Watches the tab's terminal in `host` once the daemon has started it; at once when it has.
 * Resolves once watched, or once it will not be (the host ended, the tab closed, too long).
 */
export function attachWhenStarted(
  tabId: string,
  target: SessionTarget,
  host: string,
): Promise<void> {
  waits.get(tabId)?.();
  const attach = () =>
    import('./terminalRegistry').then((registry) => registry.reattachTerminal(tabId, target, host));
  const now = chatHostOf(tabId);
  if (now?.id === host && now.terminal !== null) return attach();
  return new Promise((resolve) => {
    const done = (then: () => Promise<void> | void) => {
      stopHost();
      stopEnd();
      stopTab();
      clearTimeout(timer);
      waits.delete(tabId);
      void Promise.resolve(then()).then(() => resolve());
    };
    const stopHost = onHeldHostChange((id, changed) => {
      if (id === tabId && changed.id === host && changed.terminal !== null) done(attach);
    });
    const stopEnd = watchChatHost(host, (changed) => {
      if (changed === null || changed.state.kind === 'ended') done(() => {});
    });
    const stopTab = useTerminalStore.subscribe((state) => {
      if (!state.tabs[tabId]) done(() => {});
    });
    const timer = setTimeout(() => {
      useTerminalStore.getState().updateTab(tabId, { phase: 'exited', held: undefined });
      done(() => {});
    }, START_WAIT_MS);
    waits.set(tabId, () => done(() => {}));
  });
}

const held = new Map<string, ReturnType<typeof setTimeout> | null>();
let isFollowingPanes = false;

/** A size held back while the chat showed goes once the terminal pane is on screen. */
function followPanes(): void {
  if (isFollowingPanes) return;
  isFollowingPanes = true;
  useChatStore.subscribe((state, previous) => {
    for (const tabId of held.keys()) {
      const pane = state.chats[tabId]?.pane;
      if (pane !== 'chat' && previous.chats[tabId]?.pane === 'chat') releaseHeldSize(tabId);
    }
  });
}

function isTerminalShown(tabId: string): boolean {
  return useChatStore.getState().chats[tabId]?.pane !== 'chat';
}

/** Tells the tab's program its terminal's new size, as this tab's engine wants it told. */
export function resizeSession(tabId: string, entry: Entry, cols: number, rows: number): void {
  if (!isDaemonTab(tabId)) {
    entry.session?.resize(cols, rows);
    return;
  }
  const was = held.get(tabId);
  if (was) clearTimeout(was);
  if (!isTerminalShown(tabId)) {
    // Held until the pane comes on screen.
    held.set(tabId, null);
    followPanes();
    return;
  }
  held.set(
    tabId,
    setTimeout(() => {
      held.delete(tabId);
      const now = entries.get(tabId);
      if (now === entry && !entry.isReplaying) {
        entry.session?.resize(entry.terminal.cols, entry.terminal.rows);
      }
    }, RESIZE_SETTLE_MS),
  );
}

/** The terminal pane came on screen: a size held back while the chat showed goes now. */
export function releaseHeldSize(tabId: string): void {
  if (!held.has(tabId)) return;
  const entry = entries.get(tabId);
  if (entry) resizeSession(tabId, entry, entry.terminal.cols, entry.terminal.rows);
}

export function forgetDaemonTerminal(tabId: string): void {
  waits.get(tabId)?.();
  const timer = held.get(tabId);
  if (timer) clearTimeout(timer);
  held.delete(tabId);
}
