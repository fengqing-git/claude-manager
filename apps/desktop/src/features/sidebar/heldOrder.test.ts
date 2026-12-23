import { describe, expect, it } from 'vitest';
import type { TerminalTab } from '@/features/terminal/terminalStore';
import { inOrderOf } from './heldOrder';
import type { ConversationNode, ProjectGroup, SidebarNode, SidebarTree } from './sidebarTree';

/** A conversation's row; `tab` when one holds it, `at` for telling one reading from another. */
function row(key: string, { tab, at = 0 }: { tab?: string; at?: number } = {}): ConversationNode {
  return {
    kind: 'conversation',
    key,
    session: key.startsWith('tab:') ? null : key,
    tab: tab ? ({ id: tab } as TerminalTab) : null,
    indexed: { session: key, updatedAt: String(at) } as ConversationNode['indexed'],
    project: 'app',
    projectPath: '/work/app',
    isLinuxOnly: false,
    children: [],
  };
}

const folder = (key: string, roots: readonly (string | SidebarNode)[]): ProjectGroup => ({
  key,
  path: key,
  isLinuxOnly: false,
  updatedAt: 1,
  roots: roots.map((node) => (typeof node === 'string' ? row(node) : node)),
});

const tree = (...projects: ProjectGroup[]): SidebarTree => ({
  pinned: [],
  projects,
  byKey: new Map(),
  parentOf: new Map(),
});

const KEEPS = { keepsFolders: true };
const shape = ({ projects }: SidebarTree) =>
  Object.fromEntries(projects.map(({ key, roots }) => [key, roots.map((node) => node.key)]));

describe('the order the list stands in', () => {
  it('stays, folders and conversations both, with what is new of each', () => {
    const before = tree(folder('app', ['a', 'b', 'c']), folder('site', ['x', 'y']));
    const now = tree(folder('site', ['y', 'x']), folder('app', [row('c', { at: 9 }), 'a', 'b']));
    const held = inOrderOf(now, before, KEEPS);
    expect(Object.entries(shape(held))).toEqual([
      ['app', ['a', 'b', 'c']],
      ['site', ['x', 'y']],
    ]);
    expect(held.projects[0]?.roots[2]).toMatchObject({ key: 'c', indexed: { updatedAt: '9' } });
  });

  it('is the list’s own when nothing moved', () => {
    const before = tree(folder('app', ['a', 'b']), folder('site', ['x']));
    const now = tree(folder('app', ['a', 'b']), folder('site', ['x']));
    expect(inOrderOf(now, before, KEEPS)).toBe(now);
  });

  it('takes in what is new where it belongs, and lets go of what went', () => {
    const before = tree(folder('app', ['a', 'b', 'c']), folder('site', ['x']));
    const now = tree(
      folder('new', ['n']),
      folder('site', ['x']),
      folder('app', ['first', 'c', 'after c', 'a']),
    );
    expect(Object.entries(shape(inOrderOf(now, before, KEEPS)))).toEqual([
      ['new', ['n']],
      ['app', ['first', 'a', 'c', 'after c']],
      ['site', ['x']],
    ]);
  });

  it('keeps the place of a new conversation once it goes by its session', () => {
    const before = tree(folder('app', [row('tab:1', { tab: '1' }), 'a', 'b']));
    const now = tree(folder('app', ['a', row('said', { tab: '1' }), 'b']));
    expect(shape(inOrderOf(now, before, KEEPS))).toEqual({ app: ['said', 'a', 'b'] });
    // Cleared, a tab goes on to a conversation of its own; the one it was on keeps its row.
    const on = tree(folder('app', ['a', row('old', { tab: '1' })]));
    const cleared = tree(folder('app', [row('tab:1', { tab: '1' }), 'old', 'a']));
    expect(shape(inOrderOf(cleared, on, KEEPS))).toEqual({ app: ['tab:1', 'a', 'old'] });
  });

  it('leaves the folders to the person who arranged them', () => {
    const before = tree(folder('app', ['a', 'b']), folder('site', ['x']));
    const now = tree(folder('site', ['x']), folder('app', ['b', 'a']));
    const held = inOrderOf(now, before, { keepsFolders: false });
    expect(Object.entries(shape(held))).toEqual([
      ['site', ['x']],
      ['app', ['a', 'b']],
    ]);
  });
});
