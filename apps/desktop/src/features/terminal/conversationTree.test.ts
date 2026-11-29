import { describe, expect, it } from 'vitest';
import { buildTree, depthOf, descendantsOf } from './conversationTree';

const tab = (id: string, parent?: string) => ({ id, ...(parent ? { parent } : {}) });

describe('the conversation tree', () => {
  it('nests sub-sessions under their parent in the list’s order', () => {
    const tree = buildTree([tab('a'), tab('b', 'a'), tab('c', 'b'), tab('d', 'a'), tab('e')]);
    expect(tree.map((node) => node.tab.id)).toEqual(['a', 'e']);
    const [a] = tree;
    expect(a?.children.map((node) => [node.tab.id, node.level])).toEqual([
      ['b', 2],
      ['d', 2],
    ]);
    expect(a?.children[0]?.children.map((node) => [node.tab.id, node.level])).toEqual([['c', 3]]);
  });

  it('puts a tab whose parent is gone, or that would make a loop, at the top', () => {
    const tree = buildTree([tab('a', 'gone'), tab('b', 'c'), tab('c', 'b'), tab('d', 'd')]);
    expect(tree.map((node) => node.tab.id)).toEqual(['a', 'b', 'c', 'd']);
  });

  it('finds every tab under one, and how deep one sits', () => {
    const tabs = [tab('a'), tab('b', 'a'), tab('c', 'b'), tab('d')];
    expect(descendantsOf(tabs, 'a').map((each) => each.id)).toEqual(['b', 'c']);
    expect(depthOf(tabs, 'c')).toBe(3);
    expect(depthOf(tabs, 'd')).toBe(1);
    expect(depthOf(tabs, 'nowhere')).toBe(0);
  });
});
