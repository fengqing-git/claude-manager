import { describe, expect, it } from 'vitest';
import { forgetFolderPrefs, rememberFolderPrefs } from '@/features/claudeChat/prefs/folderPrefs';
import type { ChatHost } from '@/ipc/types';
import { liveHost } from './heldTestKit';
import { planRestore, type RestoreContext } from './restorePlan';
import type { TerminalTab } from './terminalStore';

const SESSION = '0f8fad5b-d9cb-469f-a165-70867728950e';

function context(change: Partial<RestoreContext> = {}): RestoreContext {
  return {
    appVersion: '1.0.0',
    slotOf: (instance) => ({ work: 1, personal: 2 })[instance] ?? null,
    tabs: {},
    ...change,
  };
}

const ended = (endedBy: 'exited' | 'idle' | 'daemon_restarted' | 'instance_stopping') =>
  ({ state: { kind: 'ended', endedBy }, terminal: null }) satisfies Partial<ChatHost>;

describe('putting tabs back from their hosts', () => {
  it('keeps each tab’s own id, account, order and settings', () => {
    const plan = planRestore(
      [
        liveHost({ id: 'b', order: 1, resume: SESSION, fork: true, mode: 'plan' }),
        liveHost({ id: 'a', order: 0, title: 'website' }),
        liveHost({ id: 'p', order: 0 }, { instance: 'personal' }),
      ],
      context(),
    );
    expect(plan.slots.map((slot) => [slot.slot, slot.tabs.map((tab) => tab.id)])).toEqual([
      [1, ['a', 'b']],
      [2, ['p']],
    ]);
    expect(plan.slots[0]?.tabs[1]).toMatchObject({
      kind: 'claude',
      chat: true,
      cwd: '/Users/me/Developer/app',
      resume: SESSION,
      fork: true,
      mode: 'plan',
      title: 'app',
    });
    expect(plan.slots[0]?.tabs[0]?.title).toBe('website');
  });

  it('puts none back in full access: its folder’s mode instead, or manual approval', () => {
    const again = () =>
      planRestore([liveHost({ id: 'a', order: 0, mode: 'bypass' })], context()).slots[0]?.tabs[0];
    expect(again()?.mode).toBe('default');
    rememberFolderPrefs('work', '/Users/me/Developer/app', { mode: 'acceptEdits' });
    expect(again()?.mode).toBe('acceptEdits');
    forgetFolderPrefs();
  });

  it('nests sub-sessions right after their conversation, dropping links that cannot hold', () => {
    const plan = planRestore(
      [
        liveHost({ id: 'child', order: 0, parent: 'root' }),
        liveHost({ id: 'root', order: 1 }),
        liveHost({ id: 'orphan', order: 2, parent: 'closed-long-ago' }),
        liveHost({ id: 'loop-a', order: 3, parent: 'loop-b' }),
        liveHost({ id: 'loop-b', order: 4, parent: 'loop-a' }),
      ],
      context(),
    );
    const tabs = plan.slots[0]?.tabs ?? [];
    expect(tabs.map((tab) => [tab.id, tab.parent ?? null])).toEqual([
      ['root', null],
      ['child', 'root'],
      ['orphan', null],
      ['loop-a', null],
      ['loop-b', 'loop-a'],
    ]);
  });

  it('shows the tab that was on screen, or the first, and folds what was folded', () => {
    const shown = planRestore(
      [
        liveHost({ id: 'a', order: 0 }),
        liveHost({ id: 'b', order: 1, isActive: true, isCollapsed: true }),
      ],
      context(),
    );
    expect(shown.slots[0]).toMatchObject({ active: 'b', collapsed: ['b'] });
    expect(planRestore([liveHost({ id: 'a', order: 0 })], context()).slots[0]?.active).toBe('a');
  });

  it('attaches live hosts again, the tab on screen first, and says why the others ended', () => {
    const plan = planRestore(
      [
        liveHost({ id: 'live', order: 0 }),
        liveHost({ id: 'shown', order: 1, isActive: true }),
        liveHost({ id: 'restarted', order: 2 }, ended('daemon_restarted')),
        liveHost({ id: 'stopped', order: 3 }, ended('instance_stopping')),
        liveHost({ id: 'idle', order: 4 }, ended('idle')),
        liveHost({ id: 'updated', order: 5 }, { appVersion: '0.9.0' }),
        liveHost(
          { id: 'quit', order: 6 },
          {
            terminal: {
              state: { kind: 'exited', status: { code: 0 } },
              first: 0,
              next: 9,
              size: { cols: 80, rows: 24 },
              hasViewer: false,
            },
          },
        ),
      ],
      context(),
    );
    expect(plan.attach.map((entry) => entry.tabId)).toEqual(['shown', 'live']);
    const byId = Object.fromEntries((plan.slots[0]?.tabs ?? []).map((tab) => [tab.id, tab]));
    expect(byId.live).toMatchObject({ phase: 'connecting', held: { kind: 'attaching' } });
    expect(
      ['restarted', 'stopped', 'idle', 'updated', 'quit'].map((id) => [
        byId[id]?.phase,
        byId[id]?.held,
      ]),
    ).toEqual([
      ['exited', { kind: 'ended', reason: 'daemon_restarted' }],
      ['exited', { kind: 'ended', reason: 'instance_stopping' }],
      ['exited', { kind: 'ended', reason: 'idle' }],
      ['exited', { kind: 'ended', reason: 'otherVersion' }],
      ['exited', { kind: 'ended', reason: 'exited' }],
    ]);
    expect(byId.stopped?.endedByStop).toBe(true);
    expect(plan.restored).toHaveLength(7);
  });

  it('keeps no new conversation nothing was said in, unless something of it would be lost', () => {
    const blank = (
      tab: Record<string, unknown> = {},
      parts: Record<string, unknown> = {},
      change: Partial<ChatHost> = {},
    ): ChatHost => ({
      ...liveHost({ id: 'new', newSession: SESSION, ...tab }, ended('daemon_restarted')),
      record: { v: 1, tab: { id: 'new', order: 0, newSession: SESSION, ...tab }, ...parts },
      isBlank: true,
      ...change,
    });
    const chat = { v: 2, pane: 'chat', draft: '', cards: [], rewind: null, outbox: [] };
    const waiting = [{ id: 'w1', text: 'later', images: [], state: 'waiting' }];
    const worktree = { name: 'fix', base: 'fresh', setsBase: false, isExisting: false };
    const hosts: Record<string, ChatHost> = {
      untouched: blank(),
      'with an empty box': blank({}, { chat }),
      'said in, or of an older service': blank({}, {}, { isBlank: undefined }),
      'with a draft': blank({}, { chat: { ...chat, draft: 'half a thought' } }),
      'with pictures': blank({}, { chat: { ...chat, hasAttachments: true } }),
      'with words an older app kept': blank({}, { chat: { ...chat, v: 1, waiting } }),
      'begun on a phone': blank({}, { origin: 'phone' }),
      'a sub-session': blank({ parent: 'gone' }),
      'in a worktree': blank({ worktree }),
    };
    const isKept = Object.entries(hosts).map(([name, host]) => {
      const plan = planRestore([host], context());
      expect(plan.slots[0]?.tabs).toHaveLength(1);
      expect(plan.blank.length + plan.restored.length).toBe(1);
      return [name, plan.restored.length === 1];
    });
    expect(Object.fromEntries(isKept)).toEqual({
      ...Object.fromEntries(Object.keys(hosts).map((name) => [name, true])),
      untouched: false,
      'with an empty box': false,
    });
  });

  it('leaves alone what it cannot read, ends what was closed, and follows tabs it has', () => {
    const has = { kept: { id: 'kept', slot: 1 } as TerminalTab };
    const plan = planRestore(
      [
        liveHost({ id: 'foreign' }, { record: { v: 2, tab: { id: 'foreign' } } }),
        liveHost({ id: 'gone' }, { instance: 'deleted-account' }),
        liveHost({ id: 'closed', isClosing: true }),
        liveHost({ id: 'kept' }),
        liveHost({ id: 'twice' }, { id: 'spare', ...ended('exited') }),
        liveHost({ id: 'twice' }),
      ],
      context({ tabs: has }),
    );
    expect(plan.slots.flatMap((slot) => slot.tabs.map((tab) => tab.id))).toEqual(['twice']);
    expect(plan.restored[0]?.host.id).toBe('host-twice');
    expect(plan.closing.map((host) => host.id)).toEqual(['host-closed', 'spare']);
    expect(plan.kept.map((entry) => entry.tabId)).toEqual(['kept']);
  });

  it('keeps what ended beside a live host nothing ever ran in, and ends it beside any other', () => {
    const left = (id: string) =>
      liveHost({ id }, { id: `left-${id}`, ...ended('daemon_restarted') });
    const { terminal } = liveHost({ id: 'any' });
    const chat = { instance: 'work', session: SESSION };
    const has = { here: { id: 'here', slot: 1 } as TerminalTab };
    const plan = planRestore(
      [
        left('fresh'),
        left('here'),
        left('bridged'),
        left('ran'),
        liveHost({ id: 'fresh' }, { terminal: null }),
        liveHost({ id: 'here' }, { terminal: null }),
        liveHost({ id: 'bridged' }, { terminal: null, bridge: terminal }),
        liveHost({ id: 'ran' }, { terminal: null, engine: 'daemon', chat }),
      ],
      context({ tabs: has }),
    );
    expect(plan.left.map(({ tabId, host }) => [tabId, host.id])).toEqual([
      ['fresh', 'left-fresh'],
      ['here', 'left-here'],
    ]);
    expect(plan.closing.map((host) => host.id)).toEqual(['left-bridged', 'left-ran']);
    expect(plan.restored.map(({ host }) => host.id)).toContain('host-fresh');
    expect(plan.kept.map(({ host }) => host.id)).toEqual(['host-here']);
  });
});
