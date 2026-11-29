import { describe, expect, it } from 'vitest';
import { mainModels, modelLabel, modelRowValue } from './modelCatalog';

const READ = [
  { value: 'opus', name: 'Opus 5.6', description: 'Best' },
  { value: 'haiku', name: 'Haiku 5.5' },
];

describe('model catalog', () => {
  it('prefers what /model said over the known list', () => {
    expect(mainModels(READ, ['sonnet'])).toEqual(READ);
  });

  it('falls back to the known list, cut down to what the CLI offers', () => {
    expect(mainModels([], []).map((model) => model.name)).toEqual([
      'Opus 5.5',
      'Sonnet 5.5',
      'Fable 5.2',
      'Haiku 5.5',
    ]);
    expect(
      mainModels([], ['default', 'opus', 'haiku', 'best']).map((model) => model.value),
    ).toEqual(['opus', 'haiku']);
  });

  it('names a model the same way however the CLI spells it', () => {
    expect(modelLabel('claude-opus-5-6', READ)).toBe('Opus 5.6');
    expect(modelLabel('claude-opus-5-6[1m]', READ)).toBe('Opus 5.6');
    expect(modelLabel('opus', READ)).toBe('Opus 5.6');
    expect(modelLabel('claude-opus-4-8', READ)).toBe('Opus 4.8');
    expect(modelLabel('claude-haiku-4-5-20251001', READ)).toBe('Haiku 4.5');
    expect(modelLabel('some-gateway-model', READ)).toBe('some-gateway-model');
    expect(modelLabel(null, READ)).toBe('');
  });

  it('finds the row a session model belongs to', () => {
    expect(modelRowValue('claude-opus-5-6', READ)).toBe('opus');
    expect(modelRowValue('haiku', READ)).toBe('haiku');
    expect(modelRowValue('claude-opus-5', READ)).toBe('claude-opus-5');
    expect(modelRowValue('elsewhere', READ)).toBe('elsewhere');
    expect(modelRowValue(null, READ)).toBeNull();
  });
});
