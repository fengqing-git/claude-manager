import { describe, expect, it } from 'vitest';
import { extended, markOf, NOTHING_SELECTED, toggled, withMany } from './selection';

const order = ['a', 'b', 'c', 'd', 'e'];
const ids = (selection: { ids: ReadonlySet<string> }) => [...selection.ids].sort();

describe('picking tasks', () => {
  it('picks and lets go one at a press', () => {
    const one = toggled(NOTHING_SELECTED, 'b');
    expect(ids(one)).toEqual(['b']);
    expect(ids(toggled(one, 'b'))).toEqual([]);
  });

  it('adds everything from the last press to a Shift press, either way', () => {
    const from = toggled(NOTHING_SELECTED, 'd');
    const up = extended(from, 'b', order);
    expect(ids(up)).toEqual(['b', 'c', 'd']);
    expect(up.anchor).toBe('d');
    expect(ids(extended(up, 'e', order))).toEqual(['b', 'c', 'd', 'e']);
  });

  it('takes a Shift press with nothing to start from as one press', () => {
    expect(ids(extended(NOTHING_SELECTED, 'c', order))).toEqual(['c']);
    const hidden = toggled(NOTHING_SELECTED, 'gone');
    expect(ids(extended(hidden, 'c', order))).toEqual(['c', 'gone']);
  });

  it('starts a range from where the keyboard stood', () => {
    expect(ids(extended(NOTHING_SELECTED, 'c', order, 'b'))).toEqual(['b', 'c']);
  });

  it('picks or lets go of a whole group and says how much of one is picked', () => {
    const some = toggled(NOTHING_SELECTED, 'a');
    expect(markOf(['a', 'b'], some.ids)).toBe('some');
    expect(markOf(['c'], some.ids)).toBe('none');
    const all = withMany(some, ['a', 'b'], true);
    expect(markOf(['a', 'b'], all.ids)).toBe('all');
    expect(ids(withMany(all, ['a', 'b'], false))).toEqual([]);
    expect(markOf([], all.ids)).toBe('none');
  });
});
