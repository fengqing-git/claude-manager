import { act, cleanup, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useSidebarStore } from './sidebarStore';
import type { ProjectGroup, SidebarTree } from './sidebarTree';
import { forgetOpenedProjects, useSidebarExpansion } from './useSidebarExpansion';

/** Folders by number, in this order, each with one conversation: `c1` in `/1`. */
function foldersOf(numbers: readonly number[], updatedAt = 1): ProjectGroup[] {
  return numbers.map((n) => ({
    key: `/${n}`,
    path: `/${n}`,
    isLinuxOnly: false,
    updatedAt,
    roots: [
      {
        kind: 'conversation',
        key: `c${n}`,
        session: `c${n}`,
        tab: null,
        indexed: null,
        project: `/${n}`,
        projectPath: `/${n}`,
        isLinuxOnly: false,
        children: [],
      },
    ],
  }));
}

const treeOf = (projects: ProjectGroup[]): SidebarTree => ({
  pinned: [],
  projects,
  byKey: new Map(),
  parentOf: new Map(),
});

const SEVEN = foldersOf([1, 2, 3, 4, 5, 6, 7]);
/** The seven after folders only open tabs know of. */
const withTabsIn = (numbers: readonly number[]) => treeOf([...foldersOf(numbers, 0), ...SEVEN]);

interface Page {
  account: string;
  tree: SidebarTree;
  current: string | null;
  query: string;
}

const PAGE: Page = { account: 'work', tree: treeOf(SEVEN), current: null, query: '' };

function show(given: Partial<Page> = {}) {
  const view = renderHook(
    ({ account, tree, current, query }: Page) => useSidebarExpansion(account, tree, current, query),
    { initialProps: { ...PAGE, ...given } },
  );
  return {
    ...view,
    change: (next: Partial<Page>) => view.rerender({ ...PAGE, ...next }),
    /** The numbers of the folders that are open. */
    open: () =>
      [...view.result.current.expandedKeys].map((key) => Number(String(key).split('/')[1])),
  };
}

afterEach(() => {
  cleanup();
  useSidebarStore.setState({ projects: {}, folded: {} });
  forgetOpenedProjects();
});

describe('a project the person neither opened nor folded', () => {
  it('stays open once the conversation on screen is no longer in it', () => {
    const list = show({ current: 'c7' });
    expect(list.open()).toEqual([1, 2, 3, 4, 5, 7]);
    list.change({ current: 'c1' });
    expect(list.open()).toEqual([1, 2, 3, 4, 5, 7]);
  });

  it('stays open when others come before it as the most recent', () => {
    const list = show();
    expect(list.open()).toEqual([1, 2, 3, 4, 5]);
    list.change({ tree: treeOf(foldersOf([6, 1, 2, 3, 4, 5, 7])) });
    expect(list.open()).toEqual([6, 1, 2, 3, 4, 5]);
  });

  it('stays open too when only open tabs know of it', () => {
    const list = show({ tree: withTabsIn([8]) });
    expect(list.open()).toEqual([8, 1, 2, 3, 4]);
    list.change({ tree: withTabsIn([9, 10, 11, 12, 13, 8]) });
    expect(list.open()).toEqual([9, 10, 11, 12, 13, 8, 1, 2, 3, 4]);
  });

  it('is still open when the page of its account, and no other, is built again', () => {
    show({ current: 'c7' }).unmount();
    expect(show().open()).toEqual([1, 2, 3, 4, 5, 7]);
    expect(show({ account: 'personal' }).open()).toEqual([1, 2, 3, 4, 5]);
  });

  it('folds once the person folds it, whatever is on screen', () => {
    const list = show({ current: 'c7' });
    act(() => list.result.current.toggleProject('/7'));
    list.change({ current: 'c1' });
    list.change({ current: 'c7' });
    expect(list.open()).toEqual([1, 2, 3, 4, 5]);
  });

  it('does not stay open for a search, or for a tab put back before the list is in', () => {
    const list = show({ tree: treeOf(foldersOf([7, 6], 0)) });
    expect(list.open()).toEqual([7, 6]);
    list.change({});
    expect(list.open()).toEqual([1, 2, 3, 4, 5]);
    list.change({ query: 'c' });
    expect(list.open()).toEqual([1, 2, 3, 4, 5, 6, 7]);
    list.change({});
    expect(list.open()).toEqual([1, 2, 3, 4, 5]);
  });
});

it('opens what a row is folded away in, folded for good or only while searching', () => {
  useSidebarStore.setState({ projects: { work: { '/7': false } }, folded: { work: { c7: true } } });
  const [seventh] = foldersOf([7]);
  const root = seventh?.roots[0];
  if (!seventh || !root) throw new Error('no row');
  const child = { ...root, key: 'child', session: 'child' };
  root.children = [child];
  const tree = {
    ...treeOf([seventh]),
    byKey: new Map([root, child].map((node) => [node.key, node])),
    parentOf: new Map([['child', 'c7']]),
  };
  const list = show({ tree });
  const shut = () => ['project:/7', 'c7'].filter((key) => !list.result.current.isOpen(key));
  expect(shut()).toEqual(['project:/7', 'c7']);
  act(() => list.result.current.unfold('/7', ['c7']));
  expect(shut()).toEqual([]);

  list.change({ tree, query: 'c' });
  act(() => list.result.current.toggleProject('/7'));
  act(() => list.result.current.onExpandedChange(new Set()));
  expect(shut()).toEqual(['project:/7', 'c7']);
  act(() => list.result.current.unfold('/7', ['c7']));
  expect(shut()).toEqual([]);
});
