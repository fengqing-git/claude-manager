import { expect, it } from 'vitest';
import { liveHost } from '@/features/terminal/heldTestKit';
import type { ChatHost, ChatListEntry, ChatRecord } from '@/ipc/types';
import { sessionTasksKey } from './chatTaskRows';
import { backgroundRuns, withTasks } from './useBackgroundRuns';

const TIDY = { id: 'p1', slug: 'tidy', name: 'Tidy' };
const session = (index: number) => `33333333-2222-4333-8444-55555555555${index}`;

/** A host whose daemon runner runs conversation `index`, with `record`. */
function running(index: number, record: ChatRecord): ChatHost {
  return liveHost(
    { id: `tab-${index}` },
    { engine: 'daemon', chat: { instance: 'work', session: session(index) }, record },
  );
}

const tabRecord = (index: number, more: ChatRecord = {}): ChatRecord => ({
  v: 1,
  tab: { id: `tab-${index}`, order: 0, title: 'app' },
  ...more,
});

it('says which conversations a phone started and which plugin opened the others', () => {
  const runs = backgroundRuns(
    [
      running(1, { madeFor: 'phone' }),
      running(2, { madeFor: 'plugin', plugin: TIDY }),
      running(3, tabRecord(3, { origin: 'plugin', plugin: TIDY })),
      running(4, tabRecord(4)),
    ],
    [],
  );
  expect(runs.get(session(1))).toMatchObject({ isFromPhone: true, fromPlugin: null });
  expect(runs.get(session(2))).toMatchObject({ isFromPhone: false, fromPlugin: TIDY });
  // A tab took it up from the plugin, and will give it back.
  expect(runs.get(session(3))).toMatchObject({ isFromPhone: false, fromPlugin: TIDY });
  expect(runs.get(session(4))).toMatchObject({ isFromPhone: false, fromPlugin: null });
});

it('leaves a crew member’s conversation as before: from no phone and no plugin', () => {
  const member = { madeFor: 'team', team: 'gab123', goal: 'oab123', task: 'tab123' };
  const runs = backgroundRuns([running(6, member)], []);
  expect(runs.get(session(6))).toEqual({
    activity: null,
    isAtTerminal: false,
    isExpired: false,
    isFromPhone: false,
    fromPlugin: null,
  });
});

it('tells one that only waits for its background tasks from an idle one', () => {
  const entry = (index: number, state: ChatListEntry['state'], isUnseen: boolean) => ({
    chat: { instance: 'work', session: session(index) },
    title: 'TODO',
    project: '/Users/me/Developer/app',
    updatedAt: '2026-12-13T00:00:00Z',
    state,
    isUnseen,
    isLinuxOnly: false,
    isHeadless: false,
  });
  const runs = backgroundRuns(
    [1, 2, 3, 4].map((index) => running(index, { madeFor: 'phone' })),
    [entry(1, 'idle', false), entry(2, 'replying', false), entry(3, 'idle', true)],
  );
  const running1 = [{}];
  const told = withTasks(
    runs,
    new Map([1, 2, 3].map((index) => [sessionTasksKey(session(index)), running1])),
  );
  const activities = [1, 2, 3, 4].map((index) => told.get(session(index))?.activity);
  expect(activities).toEqual(['tasks', 'working', 'unseen', null]);
  expect(told.get(session(1))).toMatchObject({ isFromPhone: true });
});

it('takes no plugin from a record that does not name one by its id', () => {
  const runs = backgroundRuns([running(5, { madeFor: 'plugin', plugin: { name: 'Tidy' } })], []);
  expect(runs.get(session(5))?.fromPlugin).toBeNull();
});

it('drops a plugin’s conversation that ended, as any other', () => {
  const entry: ChatListEntry = {
    chat: { instance: 'work', session: session(2) },
    title: 'TODO',
    project: '/Users/me/Developer/app',
    updatedAt: '2026-12-13T00:00:00Z',
    state: 'finished',
    isUnseen: false,
    isLinuxOnly: false,
    isHeadless: false,
  };
  const runs = backgroundRuns([running(2, { madeFor: 'plugin', plugin: TIDY })], [entry]);
  expect(runs.has(session(2))).toBe(false);
});
