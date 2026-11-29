import { describe, expect, it } from 'vitest';
import { compactSpan } from './rowText';

const MINUTE = 60_000;

describe('a row’s time', () => {
  it('is a few letters in English, so titles keep their room', () => {
    expect(compactSpan(20_000, 'en-US')).toBe('<1m');
    expect(compactSpan(51 * MINUTE, 'en-US')).toBe('51m');
    expect(compactSpan(130 * MINUTE, 'en-US')).toBe('2h');
    expect(compactSpan(3 * 24 * 60 * MINUTE, 'en-US')).toBe('3d');
  });

  it('leaves languages with short words to their own', () => {
    expect(compactSpan(51 * MINUTE, 'zh-TW')).toBeNull();
    expect(compactSpan(51 * MINUTE, 'ja')).toBeNull();
  });
});
