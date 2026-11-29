import { render, screen } from '@testing-library/react';
import { I18nextProvider } from 'react-i18next';
import { beforeEach, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { ArchiveStage } from '@/ipc/types';
import { ArchiveProgress } from './ArchiveProgress';
import css from './ArchiveProgress.module.css?raw';
import type { ArchiveProgressView } from './useArchiveProgress';

const EVERY: ArchiveStage[] = [
  'preparing',
  'linuxCopy',
  'linuxCheck',
  'browser',
  'scanning',
  'writing',
  'verifying',
];
const GB = 1000 ** 3;

/** What an export goes through: the app's first guess, then the daemon's stages as they run. */
const EXPORT: ArchiveProgressView[] = [
  {
    stage: 'preparing',
    stages: ['preparing', 'writing', 'verifying'],
    done: 0,
    total: 0,
    remaining: null,
  },
  {
    stage: 'preparing',
    stages: ['preparing', 'scanning', 'writing', 'verifying'],
    done: 0,
    total: 0,
    remaining: null,
  },
  { stage: 'linuxCopy', stages: EVERY, done: 3 * GB, total: 18 * GB, remaining: null },
  { stage: 'linuxCheck', stages: EVERY, done: 1 * GB, total: 18 * GB, remaining: 120 },
  { stage: 'browser', stages: EVERY, done: 0, total: 0, remaining: null },
  { stage: 'scanning', stages: EVERY, done: 5, total: 10, remaining: null },
  { stage: 'writing', stages: EVERY, done: 2 * GB, total: 9 * GB, remaining: 300 },
  { stage: 'verifying', stages: EVERY, done: 0, total: 0, remaining: null },
];

/** The declarations of the rule for exactly `selector`. */
function rule(selector: string): string {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const found = css.match(new RegExp(`(?:^|\\n)${escaped} \\{([^}]*)\\}`));
  if (!found?.[1]) throw new Error(`no rule for ${selector}`);
  return found[1];
}

describe('archive progress', () => {
  beforeEach(async () => {
    await i18n.changeLanguage('zh-TW');
  });

  it('keeps the same room through every step of an export, bar or no bar', () => {
    const { rerender } = render(<I18nextProvider i18n={i18n} />);
    for (const view of EXPORT) {
      rerender(
        <I18nextProvider i18n={i18n}>
          <ArchiveProgress kind="export" file="Work.cmaccount" progress={view} room={7} />
        </I18nextProvider>,
      );
      const list = screen.getByRole('list', { name: '匯出步驟' });
      expect(list.style.getPropertyValue('--room'), view.stage).toBe('7');
      // One bar's room, always under the step that runs, whether or not its size is known.
      const slots = list.querySelectorAll('.measure');
      expect(slots, view.stage).toHaveLength(1);
      expect(slots[0]?.closest('li')?.getAttribute('data-status'), view.stage).toBe('current');
      expect(slots[0]?.hasAttribute('data-idle'), view.stage).toBe(view.total === 0);
    }
  });

  it('never lists more than the room it keeps, which holds every row and one bar', () => {
    // The daemon's longest export fits the room the sheet asks for.
    expect(EVERY).toHaveLength(7);
    expect(rule('.steps')).toContain(
      'min-height: calc(var(--room, 0) * var(--step-height) + var(--measure-height));',
    );
    expect(rule('.steps')).toContain('align-content: start;');
    expect(rule('.step')).toContain('grid-template-rows: var(--step-height);');
    expect(rule('.measure')).toContain('height: var(--measure-height);');
    expect(rule('.measure')).toContain('grid-template-rows: 6px var(--leading-secondary);');
  });

  it('grows past the room only when the daemon lists more steps than expected', () => {
    render(
      <I18nextProvider i18n={i18n}>
        <ArchiveProgress
          kind="import"
          file="Work.cmaccount"
          progress={{
            stage: 'extracting',
            stages: ['extracting', 'browser', 'finishing'],
            done: 0,
            total: 0,
            remaining: null,
          }}
          room={1}
        />
      </I18nextProvider>,
    );
    expect(screen.getByRole('list', { name: '匯入步驟' }).style.getPropertyValue('--room')).toBe(
      '3',
    );
  });
});
