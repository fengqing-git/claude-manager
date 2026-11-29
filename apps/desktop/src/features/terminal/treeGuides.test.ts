import { describe, expect, it } from 'vitest';
import { buildTree } from './conversationTree';
import {
  contentStart,
  DEPTH_CAP,
  guidePath,
  guidesOf,
  linesWidth,
  lineX,
  type RowGuides,
  titleStart,
} from './treeGuides';

const tab = (id: string, parent?: string) => ({ id, ...(parent ? { parent } : {}) });

// a ─ b
//   ─ c ─ c1
//   ─ d
// e
const TABS = [tab('a'), tab('b', 'a'), tab('c', 'a'), tab('c1', 'c'), tab('d', 'a'), tab('e')];
const none = { top: false, bottom: false, elbow: false };
const through = { top: true, bottom: true, elbow: false };
const last = { top: true, bottom: false, elbow: true };

const pathsOf = (tabs: typeof TABS, isOpen: (id: string) => boolean = () => true) => {
  const guides = guidesOf(buildTree(tabs), isOpen);
  return (id: string) => {
    const row = guides.get(id);
    return row ? guidePath(row) : null;
  };
};

describe('the lines of the conversation list', () => {
  it('run one line from a parent past all its sub-sessions, turning only into the last', () => {
    const guides = guidesOf(buildTree(TABS), () => true);
    expect(guides.get('a')).toEqual({
      column: 1,
      lines: [{ top: false, bottom: true, elbow: false }],
    });
    expect(guides.get('b')?.lines).toEqual([through, none]);
    expect(guides.get('c')?.lines).toEqual([through, { top: false, bottom: true, elbow: false }]);
    // a's line goes on past c's sub-session, to d.
    expect(guides.get('c1')?.lines).toEqual([through, last, none]);
    expect(guides.get('d')?.lines).toEqual([last, none]);
    expect(guides.get('e')).toEqual({ column: 1, lines: [none] });
  });

  it('leave out the rows folded away, and the line that would lead to them', () => {
    const folded = guidesOf(buildTree(TABS), (id) => id !== 'c');
    expect(folded.has('c1')).toBe(false);
    expect(folded.get('c')?.lines).toEqual([through, none]);
    expect(folded.get('d')?.lines[0]).toEqual(last);

    const top = guidesOf(buildTree(TABS), (id) => id !== 'a');
    expect([...top.keys()]).toEqual(['a', 'e']);
    expect(guidePath(top.get('a') as RowGuides)).toBe('');
  });

  it('draw no elbow into a sub-session that is not the last, however many there are', () => {
    const many = [tab('p'), ...['1', '2', '3', '4'].map((id) => tab(id, 'p'))];
    const path = pathsOf(many);
    expect(['1', '2', '3'].map(path)).toEqual(['M17.5 -1V30', 'M17.5 -1V30', 'M17.5 -1V30']);
    expect(path('4')).toBe('M17.5 -1V10.5A5 5 0 0 0 22.5 15.5H28');
  });

  it('meet from row to row, so the line reads as one, and round off a little before the title', () => {
    const path = pathsOf(TABS);
    // Down from under the icon to the row's end, then on through every row to the last one.
    expect(path('a')).toBe('M17.5 24V30');
    expect(path('b')).toBe('M17.5 -1V30');
    expect(path('c')).toBe('M17.5 -1V30M35.5 24V30');
    // Into d's title, which starts at 32, 4px before it.
    expect(path('d')).toBe('M17.5 -1V10.5A5 5 0 0 0 22.5 15.5H28');
    expect(path('e')).toBe('');
  });

  it('carry a sub-session’s own sub-sessions a little inside its title, a level further in', () => {
    const path = pathsOf(TABS);
    expect(titleStart(2)).toBe(32);
    expect(titleStart(3)).toBe(48);
    expect(lineX(2)).toBe(35.5);
    // a's line goes past; c's line runs under its title and rounds off before c1's at 48.
    expect(path('c1')).toBe('M17.5 -1V30M35.5 -1V10.5A5 5 0 0 0 40.5 15.5H44');
  });

  it('share the deepest line past the cap, as the rows share its indent', () => {
    const chain = ['1', '2', '3', '4', '5', '6'].map((id, index) =>
      tab(id, index === 0 ? undefined : String(index)),
    );
    const guides = guidesOf(buildTree([...chain, tab('4b', '4')]), () => true);
    expect(guides.get('6')?.column).toBe(DEPTH_CAP);
    expect(guides.get('6')?.lines).toHaveLength(DEPTH_CAP - 1);
    const path = (id: string) => guidePath(guides.get(id) as RowGuides);
    // 4 is 3's last and leads on to its own; 5 is not 4's last; 6 is 5's last, 4b is 4's.
    expect(path('4')).toBe('M51.5 -1V10.5A5 5 0 0 0 56.5 15.5H60M51.5 10.5V30');
    expect(path('5')).toBe('M51.5 -1V30');
    expect(path('6')).toBe('M51.5 -1V10.5A5 5 0 0 0 56.5 15.5H60M51.5 10.5V30');
    expect(path('4b')).toBe('M51.5 -1V10.5A5 5 0 0 0 56.5 15.5H60');
  });

  it('start a row at its icon on top and at its title below', () => {
    expect([1, 2, 3, 4].map(contentStart)).toEqual([10, 32, 48, 64]);
    // Wide enough for the elbow and the row's own line.
    expect([1, 2, 3, 4].map(linesWidth)).toEqual([32, 37, 53, 64]);
  });
});
