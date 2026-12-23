import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { readDraft, setDraftText } from '@/features/claudeChat/draft/draftStore';
import { currentUpdateWait, waitForTurns } from '@/features/updates/updateWaitStore';
import { chatHostOf } from './chatHosts';
import { pass, playHeldChats, SLOT, tabOf, terminal, until } from './heldChatPlay';
import { terminalLog } from './heldTestKit';

vi.mock('@xterm/xterm', async () => ({ Terminal: (await import('./heldTestKit')).FakeTerminal }));
vi.mock('@xterm/addon-fit', async () => ({ FitAddon: (await import('./heldTestKit')).FakeFit }));
vi.mock('@xterm/addon-search', () => ({ SearchAddon: class {} }));
vi.mock('@xterm/addon-unicode11', () => ({ Unicode11Addon: class {} }));
vi.mock('@xterm/addon-web-links', () => ({ WebLinksAddon: class {} }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    onContextLoss() {}
  },
}));

const app = playHeldChats();
const TIMEOUT = 60_000;

beforeEach(() => app.setUp());
afterEach(() => app.tearDown());

describe('reopening the app around the mock', () => {
  it(
    'puts a chat tab back under its own id, its `claude` still running, its screen replayed',
    async () => {
      const tabId = await app.openChat();
      const [before] = app.hosts();
      expect(before).toMatchObject({ state: { kind: 'live' }, terminal: { hasViewer: true } });
      terminalLog.length = 0;
      await app.relaunch('plain');
      expect(terminal().order[SLOT]).toEqual([tabId]);
      await until(() => tabOf(tabId).phase === 'ready' && tabOf(tabId).held === undefined);
      expect(terminalLog).toContain('reset');
      expect(terminalLog.some((entry) => entry.startsWith('write '))).toBe(true);
      const [after] = app.hosts();
      expect(after?.id).toBe(before?.id);
      expect(after?.terminal).toMatchObject({ state: { kind: 'running' }, hasViewer: true });
    },
    TIMEOUT,
  );

  it.each([
    ['serviceRestarted', 'daemon_restarted'],
    ['accountStopped', 'instance_stopping'],
    ['idle', 'idle'],
    ['otherVersion', 'otherVersion'],
  ] as const)(
    'after %s, shows the tab ended and starts nothing',
    async (kind, reason) => {
      const tabId = await app.openChat();
      await app.say(tabId, 'hello');
      await app.relaunch(kind);
      await pass(500);
      expect(tabOf(tabId)).toMatchObject({ phase: 'exited', held: { kind: 'ended', reason } });
      expect(app.hosts().every((host) => !host.terminal?.hasViewer)).toBe(true);
    },
    TIMEOUT,
  );

  it.each(['serviceRestarted', 'accountStopped', 'idle'] as const)(
    'after %s, leaves no new conversation nothing was said in, unless its box holds words',
    async (kind) => {
      const spoken = await app.openChat();
      await app.say(spoken, 'hello');
      const drafted = await app.openChat();
      setDraftText(drafted, 'not sent yet');
      const untouched = await app.openChat();
      const [, , last] = app.hosts();
      expect(chatHostOf(untouched)?.id).toBe(last?.id);
      await app.relaunch(kind);
      await pass(500);
      expect(terminal().order[SLOT]).toEqual([spoken, drafted]);
      expect(readDraft(drafted).text).toBe('not sent yet');
      expect(app.hosts().map((host) => host.id)).not.toContain(last?.id);
      expect(app.hosts()).toHaveLength(2);
    },
    TIMEOUT,
  );

  it(
    'ends a wait to update, as quitting the app does',
    async () => {
      const tabId = await app.openChat();
      waitForTurns('0.2.0', false, [{ tabId, slot: SLOT, work: 'working' }]);
      expect(currentUpdateWait().kind).toBe('waiting');
      await app.relaunch('plain');
      expect(currentUpdateWait().kind).toBe('idle');
    },
    TIMEOUT,
  );

  it(
    'continues an ended tab in a new host, which the daemon runs',
    async () => {
      const tabId = await app.openChat();
      await app.say(tabId, 'hello');
      const [old] = app.hosts();
      await app.relaunch('serviceRestarted');
      await app.carryOn(tabId);
      await until(() => tabOf(tabId).phase === 'ready' && tabOf(tabId).held === undefined);
      const live = app.hosts().filter((host) => host.state.kind === 'live');
      expect(live).toHaveLength(1);
      const [now] = live;
      expect(now?.id).not.toBe(old?.id);
      expect(now).toMatchObject({ engine: 'daemon', terminal: { state: { kind: 'running' } } });
      expect(chatHostOf(tabId)?.id).toBe(now?.id);
    },
    TIMEOUT,
  );
});
