import { afterAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type {
  CrewDashboardProblem,
  CrewDashboardProblemKind,
  CrewMetric,
  CrewMetricFault,
} from '@/ipc/types';
import {
  axisOf,
  changeOf,
  formatChange,
  formatDay,
  formatExact,
  formatValue,
  isStale,
  localDay,
  METRIC_DAYS,
  problemWords,
  shiftDay,
  toneOf,
  withUnit,
} from './dashboardModel';
import { nearestDay, plot } from './plot';

const t = i18n.t.bind(i18n);
const TODAY = '2026-12-07';

function metric(days: Record<string, number>, more: Partial<CrewMetric> = {}): CrewMetric {
  const list = Object.entries(days).map(([day, value]) => ({ day, value }));
  return { key: 'merged', label: 'Merged', value: list.at(-1)?.value ?? 0, days: list, ...more };
}

describe('days', () => {
  it('are this computer’s, across months, years and clock changes', () => {
    expect(localDay(new Date(2026, 11, 7, 23, 59))).toBe('2026-12-07');
    expect(shiftDay('2026-03-01', -1)).toBe('2026-02-28');
    expect(shiftDay('2024-03-01', -1)).toBe('2024-02-29');
    expect(shiftDay('2026-12-31', 1)).toBe('2027-01-01');
    expect(shiftDay('2026-03-29', 1)).toBe('2026-03-30');
    expect(shiftDay('2026-11-01', 1)).toBe('2026-11-02');
    expect(shiftDay(TODAY, -29)).toBe('2026-11-08');
  });

  it('are said briefly at the chart’s edge, and in full elsewhere', () => {
    expect(formatDay(TODAY, 'en', 'short')).toBe('12/7');
    expect(formatDay(TODAY, 'en')).toBe('Mon, Dec 7');
  });
});

describe('a trend’s axis', () => {
  it('spans the last 30 days up to today, leaving out what is older or later', () => {
    const axis = axisOf(
      metric({
        '2026-11-07': 1,
        '2026-11-08': 2,
        '2026-12-05': 3,
        '2026-12-07': 4,
        '2026-12-08': 9,
      }),
      TODAY,
    );
    expect(axis).toHaveLength(METRIC_DAYS);
    expect(axis[0]).toEqual({ day: '2026-11-08', value: 2 });
    expect(axis.at(-1)).toEqual({ day: TODAY, value: 4 });
    expect(axis.at(-2)).toEqual({ day: '2026-12-06' });
    expect(axis.filter((point) => point.value !== undefined)).toHaveLength(3);
  });

  it('is empty when nothing was read in those days', () => {
    expect(axisOf(metric({}), TODAY).every((point) => point.value === undefined)).toBe(true);
  });
});

describe('a change since yesterday', () => {
  it('is coloured by its direction and by which way is better', () => {
    expect(toneOf(3, 'up')).toBe('ok');
    expect(toneOf(-3, 'up')).toBe('danger');
    expect(toneOf(3, 'down')).toBe('danger');
    expect(toneOf(-3, 'down')).toBe('ok');
    expect(toneOf(3, undefined)).toBe('neutral');
    expect(toneOf(0, 'up')).toBe('neutral');
  });

  it('compares the latest value with yesterday’s', () => {
    const read = metric({ '2026-12-06': 9, [TODAY]: 12 }, { value: 12, better: 'up' });
    expect(changeOf(read, TODAY)).toEqual({ by: 3, tone: 'ok' });
  });

  it('is none unless today and yesterday were both read', () => {
    expect(changeOf(metric({ '2026-12-05': 9, [TODAY]: 12 }), TODAY)).toBeUndefined();
    expect(changeOf(metric({ '2026-12-05': 9, '2026-12-06': 12 }), TODAY)).toBeUndefined();
  });

  it('is no change when it rounds to nothing', () => {
    const read = metric({ '2026-12-06': 0.1 + 0.2, [TODAY]: 0.3 }, { value: 0.3, better: 'down' });
    expect(changeOf(read, TODAY)).toEqual({ by: 0, tone: 'neutral' });
  });
});

describe('numbers', () => {
  it('keep up to two decimals, and are short from ten thousand', () => {
    expect(formatValue(12, 'en')).toBe('12');
    expect(formatValue(81.456, 'en')).toBe('81.46');
    expect(formatValue(9_999.5, 'en')).toBe('9,999.5');
    expect(formatValue(12_480, 'en')).toBe('12.5K');
    expect(formatValue(12_480, 'zh-TW')).toBe('1.2萬');
    expect(formatValue(-0, 'en')).toBe('0');
    expect(formatExact(12_480, 'en')).toBe('12,480');
  });

  it('say a change with its sign', () => {
    expect(formatChange(3, 'en')).toBe('+3');
    expect(formatChange(-0.5, 'en')).toBe('-0.5');
    expect(formatChange(0, 'en')).toBe('0');
    expect(formatChange(15_000, 'en')).toBe('+15K');
  });

  it('carry their unit, tight where it is a sign', () => {
    expect(withUnit('4', 'tasks')).toBe('4 tasks');
    expect(withUnit('81.4', '%')).toBe('81.4%');
    expect(withUnit('4', undefined)).toBe('4');
  });
});

describe('a check that did not work', () => {
  it('leaves the numbers of an earlier one', () => {
    const at = '2026-12-07T10:00:00Z';
    expect(isStale({ readAt: '2026-12-07T09:50:00Z', checkedAt: at })).toBe(true);
    expect(isStale({ readAt: at, checkedAt: at })).toBe(false);
    expect(isStale({ checkedAt: at })).toBe(false);
  });
});

const KINDS: CrewDashboardProblemKind[] = [
  'not_run',
  'timed_out',
  'exited',
  'not_json',
  'metric',
  'too_many',
  'status',
];
const FAULTS: CrewMetricFault[] = ['not_object', 'key', 'repeated', 'value', 'better'];
const DETAIL = 'cannot open {file}: no such file';

function problems(): CrewDashboardProblem[] {
  return [
    ...KINDS.filter((kind) => kind !== 'metric').map((kind) => ({ kind, code: 2, count: 14 })),
    { kind: 'exited' },
    ...FAULTS.map((fault) => ({ kind: 'metric' as const, metric: 3, fault })),
  ];
}

describe('what went wrong', () => {
  afterAll(() => i18n.changeLanguage('zh-TW'));

  it.each(['zh-TW', 'zh-CN', 'en', 'ja'])('is worded in %s', async (language) => {
    await i18n.changeLanguage(language);
    const said = problems().map((problem) => problemWords({ ...problem, detail: DETAIL }, t));
    for (const words of said) {
      expect(words.text).not.toMatch(/[{}]|crew\./);
      expect(words.text).not.toContain('no such file');
      expect(words.detail).toBe(DETAIL);
    }
    expect(new Set(said.map((words) => words.text)).size).toBe(said.length);
  });

  it('names the metric, the code and the count', async () => {
    await i18n.changeLanguage('zh-TW');
    const text = (problem: CrewDashboardProblem) => problemWords(problem, t).text;
    expect(text({ kind: 'metric', metric: 6, fault: 'value' })).toBe(
      '第 6 項沒有顯示：value 缺少或不是數字。',
    );
    expect(text({ kind: 'exited', code: 3 })).toBe('指令以結束碼 3 結束。');
    expect(text({ kind: 'too_many', count: 14 })).toBe('印出了 14 項，只顯示前 12 項。');
    expect(problemWords({ kind: 'timed_out' }, t)).toEqual({ text: '指令 60 秒內沒有結束。' });
  });
});

describe('a plotted trend', () => {
  const frame = { width: 100, height: 50, inset: { top: 5, right: 0, bottom: 5, left: 0 } };
  const axis = [1, 3, undefined, 2, undefined, 5, 4].map((value, index) =>
    value === undefined ? { day: `d${index}` } : { day: `d${index}`, value },
  );

  it('breaks its line where a day was not read, and dots a day alone', () => {
    const plotted = plot(axis, frame);
    expect(plotted.range).toEqual({ low: 1, high: 5 });
    expect(plotted.lines).toEqual(['M0,45L16.67,25', 'M83.33,5L100,15']);
    expect(plotted.areas[0]).toBe('M0,45L0,45L16.67,25L16.67,45Z');
    expect(plotted.lone).toEqual([{ x: 50, y: 35 }]);
    expect(plotted.spots[2]).toBeUndefined();
  });

  it('lies across the middle when every value is the same', () => {
    const plotted = plot(
      [
        { day: 'a', value: 4 },
        { day: 'b', value: 4 },
      ],
      frame,
    );
    expect(plotted.lines).toEqual(['M0,25L100,25']);
  });

  it('has nothing to draw without values', () => {
    expect(plot([{ day: 'a' }, { day: 'b' }], frame)).toMatchObject({ lines: [], lone: [] });
  });

  it('finds the day nearest the pointer', () => {
    expect(nearestDay(40, 7, frame)).toBe(2);
    expect(nearestDay(-20, 7, frame)).toBe(0);
    expect(nearestDay(140, 7, frame)).toBe(6);
  });
});
