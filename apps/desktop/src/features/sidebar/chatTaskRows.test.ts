import { describe, expect, it } from 'vitest';
import type { TerminalTab } from '@/features/terminal/terminalStore';
import type { IndexedConversation } from '@/ipc/types';
import {
  type ChatTaskRef,
  MAX_CHAT_TASK_ROWS,
  placeTasks,
  refsKey,
  refsOfRunning,
  sessionTasksKey,
  tabTasksKey,
} from './chatTaskRows';
import { buildSidebarTree, type SidebarNode } from './sidebarTree';

const APP = '/Users/me/Developer/app';
const SESSION = '00000000-0000-4000-8000-000000000001';

const ref = (id: string, cliId: string | null, parent: string | null = null): ChatTaskRef => ({
  id,
  cliId,
  parent,
  title: `task ${id}`,
  startedAt: 1000,
});

function conversation(): IndexedConversation {
  return {
    session: SESSION,
    project: APP,
    cwd: APP,
    isTitleCustom: false,
    isPasteOnly: false,
    createdAt: '2026-11-25T08:00:00.000Z',
    updatedAt: '2026-11-25T09:00:00.000Z',
    isOpen: true,
    isHeadless: false,
    prompt: 'Fix the parser',
  };
}

const tab = (id: string): TerminalTab => ({
  id,
  slot: 1,
  kind: 'claude',
  cwd: APP,
  chat: true,
  title: 'app',
  phase: 'ready',
  exitCode: null,
  endedByStop: false,
  error: null,
});

function tree(chatTasks: ReadonlyMap<string, readonly ChatTaskRef[]>, withTab = false) {
  return buildSidebarTree({
    tabs: withTab ? [{ tab: tab('t1'), session: SESSION }] : [],
    conversations: [conversation()],
    projects: [],
    links: new Map(),
    pins: new Map(),
    chatTasks,
  });
}

const shape = (nodes: readonly SidebarNode[]): unknown[] =>
  nodes.map((node) => (node.children.length > 0 ? [node.key, shape(node.children)] : node.key));

describe('the rows of a conversation’s running tasks', () => {
  it('put what a subagent started under it, and never a child without its parent', () => {
    const refs = [ref('c1', 'a1'), ref('c2', 'a2', 'a1'), ref('c3', 'a3', 'a2'), ref('b', null)];
    const { placed, rest } = placeTasks(refs, 3);
    expect(placed.map(({ ref: shown, under }) => [shown.id, under])).toEqual([
      ['c1', null],
      ['c2', 'c1'],
      ['c3', 'c2'],
    ]);
    expect(rest).toBe(1);
  });

  it('hang under the conversation that runs them, with a count of the rest', () => {
    const refs = Array.from({ length: MAX_CHAT_TASK_ROWS + 2 }, (_, index) =>
      ref(`c${index}`, `a${index}`),
    );
    const built = tree(new Map([[sessionTasksKey(SESSION), refs]]));
    const holder = built.byKey.get(SESSION);
    const rows = holder?.children ?? [];
    expect(rows.filter((node) => node.kind === 'chatTask')).toHaveLength(MAX_CHAT_TASK_ROWS);
    const more = rows.at(-1);
    expect(more?.kind === 'chatTasksMore' && more.count).toBe(2);
  });

  it('come from the tab that holds the conversation, else from the daemon', () => {
    const daemon = [ref('d1', 'a1')];
    const ofTab = [ref('t1', 'a1'), ref('t2', 'a2', 'a1')];
    const both = new Map([
      [sessionTasksKey(SESSION), daemon],
      [tabTasksKey('t1'), ofTab],
    ]);
    const held = tree(both, true).byKey.get(SESSION);
    expect(shape(held?.children ?? [])).toEqual([
      [`chatTask:${SESSION}:t1`, [`chatTask:${SESSION}:t2`]],
    ]);
    const nested = held?.children[0]?.children[0];
    expect(nested?.kind === 'chatTask' && nested.parentTitle).toBe('task t1');
    const alone = tree(both).byKey.get(SESSION);
    const [only] = alone?.children ?? [];
    expect(only?.kind === 'chatTask' && only.source).toEqual({ kind: 'daemon', session: SESSION });
  });

  it('change the tree only when which tasks run changes', () => {
    const first = refsOfRunning([
      {
        id: 'c1',
        kind: 'agent',
        title: 'Read',
        detail: 'Explore',
        isBackground: true,
        startedAt: '2026-11-25T09:00:00Z',
        cliId: 'a1',
        model: 'claude-haiku-5',
      },
    ]);
    const later = refsOfRunning([
      {
        id: 'c1',
        kind: 'agent',
        title: 'Read',
        detail: 'Explore',
        isBackground: true,
        startedAt: '2026-11-25T09:00:00Z',
        cliId: 'a1',
        model: 'claude-opus-5-5',
        latestStep: {
          id: 's1',
          tool: 'Read',
          state: 'running',
          output: '',
          startedAt: '2026-11-25T09:00:01Z',
          isBlocked: false,
        },
      },
    ]);
    expect(refsKey(later)).toBe(refsKey(first));
    expect(first[0]?.startedAt).toBe(Date.parse('2026-11-25T09:00:00Z'));
  });
});
