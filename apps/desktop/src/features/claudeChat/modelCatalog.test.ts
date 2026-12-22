import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import {
  effortName,
  fittingEffort,
  isEffort,
  isEffortWord,
  modelLabel,
  modelRows,
  offeredEfforts,
  rowOf,
} from './modelCatalog';
import { parseBridgeLine } from './protocol';

const ROWS = modelRows([
  {
    id: 'opus',
    label: 'Opus 6',
    description: 'Best',
    model: 'claude-opus-6',
    efforts: ['low', 'high', 'ultra', 'max'],
    hasFast: true,
  },
  { id: 'sonnet', label: 'Sonnet 5.6', model: 'claude-sonnet-5-6', efforts: ['low', 'high'] },
  { id: 'haiku', label: 'Haiku 5.5', model: 'claude-haiku-5-5', efforts: [], hasFast: false },
  { id: 'claude-opus-5-6', label: 'claude-opus-5-6', isOlder: true },
]);
const rowValue = (model: string | null) => rowOf(model, ROWS)?.value;

describe('the rows of a list', () => {
  it('keeps all the daemon says, and no more', () => {
    expect(ROWS[0]).toEqual({
      value: 'opus',
      name: 'Opus 6',
      description: 'Best',
      model: 'claude-opus-6',
      efforts: ['low', 'high', 'ultra', 'max'],
      hasFast: true,
    });
    expect(ROWS[2]).toMatchObject({ efforts: [], hasFast: false });
  });

  it('names a row that came with its id alone', () => {
    expect(ROWS[3]).toEqual({ value: 'claude-opus-5-6', name: 'Opus 5.6', isOlder: true });
    expect(modelRows([{ id: 'my-gateway', label: '' }])).toEqual([
      { value: 'my-gateway', name: 'my-gateway' },
    ]);
  });

  /** An earlier Claude Manager can pass on the CLI's own menu, by its ids alone. */
  it('has models to choose only: neither the CLI’s own default nor a long-context variant', () => {
    const ids = ['default', 'best', 'opus', 'opus[1m]', 'haiku', 'claude-opus-5-5[1m]'];
    expect(modelRows(ids.map((id) => ({ id, label: id })))).toEqual([
      { value: 'best', name: 'Best' },
      { value: 'opus', name: 'Opus' },
      { value: 'haiku', name: 'Haiku' },
    ]);
  });

  it('finds the one a session’s model belongs to, however the CLI spells it', () => {
    expect(rowValue('claude-opus-6')).toBe('opus');
    expect(rowValue('claude-opus-6[1m]')).toBe('opus');
    expect(rowValue('haiku')).toBe('haiku');
    expect(rowValue('claude-sonnet-5-6-20261101')).toBe('sonnet');
    expect(rowValue('claude-opus-5-6')).toBe('claude-opus-5-6');
    expect(rowValue('claude-opus-5')).toBeUndefined();
    expect(rowValue(null)).toBeUndefined();
  });
});

describe('a model’s name', () => {
  it('is the list’s, else what its id says, else the id', () => {
    expect(modelLabel('opus', ROWS)).toBe('Opus 6');
    expect(modelLabel('claude-opus-4-8', ROWS)).toBe('Opus 4.8');
    expect(modelLabel('claude-haiku-4-5-20251001', ROWS)).toBe('Haiku 4.5');
    expect(modelLabel('claude-saga-7-1')).toBe('Saga 7.1');
    expect(modelLabel('some-gateway-model[1m]', ROWS)).toBe('some-gateway-model');
    expect(modelLabel(null, ROWS)).toBe('');
  });
});

describe('efforts', () => {
  it('are one plain word each, known here or not; `auto` is none', () => {
    for (const word of ['low', 'xhigh', 'ultra', 'x-high_2']) expect(isEffort(word)).toBe(true);
    for (const word of ['auto', '', 'High', 'very high', '-high', 'a'.repeat(21), null]) {
      expect(isEffort(word)).toBe(false);
    }
  });

  it('are spelled by one rule wherever one is read, `auto` among them', () => {
    const level = (word: unknown) => {
      const event = { kind: 'effort', requestId: null, level: word, text: '' };
      return parseBridgeLine(JSON.stringify({ type: 'event', event }));
    };
    for (const word of ['low', 'ultra', 'x-high_2', 'auto', 'a'.repeat(20)]) {
      expect(isEffortWord(word), word).toBe(true);
      expect(level(word), word).toMatchObject({ event: { kind: 'effort', level: word } });
    }
    for (const word of ['', 'High', 'very high', '-high', 'a'.repeat(21), 3]) {
      expect(isEffortWord(word), String(word)).toBe(false);
      expect(level(word), String(word)).toBeNull();
    }
  });

  it('read in words, one without words as the CLI spells it', () => {
    const t = i18n.getFixedT('en');
    expect(effortName('xhigh', t)).toBe('Extra');
    expect(effortName('ultra', t)).toBe('Ultra');
  });

  it('fit the model: the one asked for, else the nearest below, else its lowest', () => {
    expect(fittingEffort('high', ['low', 'high'])).toBe('high');
    expect(fittingEffort('xhigh', ['low', 'high'])).toBe('high');
    expect(fittingEffort('low', ['medium', 'high'])).toBe('medium');
    // The list says where an effort nobody here knows stands.
    expect(fittingEffort('ultra', ['low', 'high', 'max'], ROWS)).toBe('high');
    expect(fittingEffort('ultra', ['low', 'high', 'max'])).toBe('max');
  });

  it('are none for a model that takes none, and as asked where that is not known', () => {
    expect(fittingEffort('high', [])).toBeNull();
    expect(fittingEffort('high', undefined)).toBe('high');
  });

  it('of an unknown model are all that the list names', () => {
    expect(offeredEfforts(ROWS)).toEqual(['low', 'high', 'ultra', 'max']);
    expect(offeredEfforts([])).toEqual(['low', 'medium', 'high', 'xhigh', 'max']);
  });
});
