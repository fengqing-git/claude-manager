import { describe, expect, it } from 'vitest';
import { clockText } from './when';

const NOW = new Date(2026, 11, 22, 10, 0).getTime();
const at = (day: number, hour: number, minute = 0) =>
  new Date(2026, 11, day, hour, minute).getTime();

describe('a moment in few words', () => {
  it.each([
    ['zh-CN', '周四 09:00'],
    ['zh-TW', '週四 09:00'],
    ['en', 'Thu 09:00'],
    ['ja', '木曜 09:00'],
  ])('writes the day of the week before the time, a space between them: %s', (locale, words) => {
    expect(clockText(at(24, 9), NOW, locale)).toBe(words);
  });

  it('keeps the first letter of Sunday in Japanese, which is also the last', () => {
    expect(clockText(at(27, 9), NOW, 'ja')).toBe('日曜 09:00');
  });

  it.each(['zh-CN', 'zh-TW', 'en', 'ja'])('writes only the time of one today: %s', (locale) => {
    expect(clockText(at(22, 18, 40), NOW, locale)).toBe('18:40');
    expect(clockText(at(22, 0, 5), NOW, locale)).toBe('00:05');
  });

  it('writes the date of what is past, or a week away', () => {
    expect(clockText(at(21, 9), NOW, 'zh-CN')).toBe('12/21 09:00');
    expect(clockText(at(30, 9), NOW, 'ja')).toBe('12/30 09:00');
  });
});
