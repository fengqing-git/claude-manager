import { describe, expect, it } from 'vitest';
import { SIDEBAR_WIDTHS } from '@/app/uiPreferences';
import { columnMins, type PanelMode } from './chatColumns';
import { narrowOf } from './useNarrow';

const SIDEBARS = [0, SIDEBAR_WIDTHS.min, SIDEBAR_WIDTHS.default, SIDEBAR_WIDTHS.max];

describe('the columns of 對話', () => {
  it.each([
    ['list', false],
    ['task', false],
    ['list', true],
  ] as const)('never need more room than there is, with a %s, hidden: %s', (mode, isHidden) => {
    const { goals, middle, panel } = columnMins(mode);
    for (let page = 700; page <= 2000; page += 1) {
      for (const sidebar of SIDEBARS) {
        const width = page - sidebar;
        const { isGoalsDrawer, isPanelDrawer } = narrowOf(page, width, mode, isHidden);
        const isPanelOut = !isPanelDrawer && !isHidden;
        const needed = (isGoalsDrawer ? 0 : goals) + middle + (isPanelOut ? panel : 0);
        // With both sides drawers the conversation takes whatever is left.
        if (!isGoalsDrawer || !isPanelDrawer) {
          expect(needed, `${page} beside ${sidebar}`).toBeLessThanOrEqual(width);
        }
      }
    }
  });

  it('stand side by side in a window of 1192 beside the narrowest sidebar', () => {
    for (const mode of ['list', 'task'] satisfies PanelMode[]) {
      expect(narrowOf(1192, 1192 - SIDEBAR_WIDTHS.min, mode)).toEqual({
        isGoalsDrawer: false,
        isPanelDrawer: false,
      });
    }
  });

  it('give the goals the room of hidden tasks, in the window as it first opens too', () => {
    const width = 1180 - SIDEBAR_WIDTHS.default;
    expect(narrowOf(1180, width, 'list')).toEqual({ isGoalsDrawer: true, isPanelDrawer: false });
    expect(narrowOf(1180, width, 'list', true)).toEqual({
      isGoalsDrawer: false,
      isPanelDrawer: false,
    });
  });

  it('are as they were in a narrow window, whether the tasks are hidden or not', () => {
    for (let page = 700; page < 1000; page += 1) {
      for (const sidebar of SIDEBARS) {
        const width = page - sidebar;
        expect(narrowOf(page, width, 'list', true)).toEqual(narrowOf(page, width, 'list'));
      }
    }
  });

  it('lay the panel over the conversation below 1000', () => {
    expect(narrowOf(999, 999, 'task').isPanelDrawer).toBe(true);
    expect(narrowOf(1000, 1000, 'task').isPanelDrawer).toBe(false);
  });
});
