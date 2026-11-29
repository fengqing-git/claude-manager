import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { taskName, taskNames, withoutTaskNumbers } from './taskTitle';

const zh = i18n.getFixedT('zh-TW');
const en = i18n.getFixedT('en');
const list = (names: readonly string[]) => names.join('、');

describe('a task named in a sentence', () => {
  it('is its quoted title, its own quotes nested, never its number', () => {
    expect(taskName(zh, '加上「記住我」')).toBe('「加上『記住我』」');
    expect(taskName(en, 'Login page')).toBe('“Login page”');
    expect(taskName(zh, '  ')).toBe('「未命名的任務」');
  });

  it('counts the tasks the list no longer has instead of naming them', () => {
    expect(taskNames(zh, ['報表', undefined], list)).toBe('「報表」、一個任務');
    expect(taskNames(zh, [undefined, undefined], list).trim()).toBe('2 個任務');
    expect(taskNames(en, [undefined, 'Report'], (names) => names.join(', '))).toBe(
      '“Report”, a task',
    );
  });
});

describe('Claude Manager’s words about a task', () => {
  const titles: Record<string, string> = { 'T-0012': 'Login page' };
  const titleOf = (number: string) => titles[number];

  it('name the tasks stored notices gave by number, by title or as 「a task」', () => {
    expect(
      withoutTaskNumbers(
        'It cannot start: it depends on T-0012 (cancelled), T-0099 (failed), which will not be accepted.',
        titleOf,
      ),
    ).toBe(
      'It cannot start: it depends on "Login page" (cancelled), a task (failed), which will not be accepted.',
    );
    expect(withoutTaskNumbers('Paused so that the urgent task T-0012 could start.', titleOf)).toBe(
      'Paused so that the urgent task "Login page" could start.',
    );
  });

  it('leave branches, paths and other words alone', () => {
    const words = 'Branch cm/lucky/T-0012-2 exists; see ~/T-0012.log and AT-0012.';
    expect(withoutTaskNumbers(words, titleOf)).toBe(words);
  });
});
