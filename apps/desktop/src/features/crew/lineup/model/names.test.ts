import { describe, expect, it } from 'vitest';
import { freeName, nameProblem } from './names';

const members = [
  { id: 'm1', name: '前端' },
  { id: 'm2', name: 'QA' },
];

describe('a card’s name', () => {
  it('is unique regardless of case and of the spaces around it', () => {
    expect(nameProblem(' qa ', members)).toBe('taken');
    expect(nameProblem('前端', members)).toBe('taken');
    expect(nameProblem('前端', members, 'm1')).toBeNull();
    expect(nameProblem('qa', members, 'm2')).toBeNull();
    expect(nameProblem('後端', members)).toBeNull();
  });

  it('is not empty and not longer than 32 characters', () => {
    expect(nameProblem('  ', members)).toBe('empty');
    expect(nameProblem('字'.repeat(33), members)).toBe('long');
    expect(nameProblem('😀'.repeat(32), members)).toBeNull();
  });

  it('takes a number when the one wanted is taken', () => {
    expect(freeName('後端', ['前端'])).toBe('後端');
    expect(freeName('前端', ['前端', '前端 2'])).toBe('前端 3');
    expect(freeName('qa', ['QA'])).toBe('qa 2');
  });
});
