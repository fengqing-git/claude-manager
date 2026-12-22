import { afterEach, describe, expect, it } from 'vitest';
import { DEFAULT_LANGUAGE, i18n, LANGUAGES } from '@/i18n';
import { marked, unmarked } from './rewoundOriginal';

const NONE: ReadonlySet<string> = new Set();

afterEach(async () => {
  await i18n.changeLanguage(DEFAULT_LANGUAGE);
});

describe('the mark of a conversation from before a rewind', () => {
  it.each([
    ['zh-CN', '（回退前）修正登录', '（回退前 2）修正登录'],
    ['zh-TW', '（倒回前）修正登录', '（倒回前 2）修正登录'],
    ['ja', '（巻き戻し前）修正登录', '（巻き戻し前 2）修正登录'],
    ['en', '(Before rewind) 修正登录', '(Before rewind 2) 修正登录'],
  ])('is in the words of the app: %s', async (language, first, second) => {
    await i18n.changeLanguage(language);
    expect(marked('修正登录', NONE)).toBe(first);
    expect(marked('修正登录', new Set([first]))).toBe(second);
  });

  it('comes off, and is never put on twice, whichever language it was given in', async () => {
    const taken = new Set<string>();
    for (const language of LANGUAGES) {
      await i18n.changeLanguage(language);
      for (let count = 0; count < 12; count += 1) taken.add(marked('Fix login', taken));
    }
    expect(taken.size).toBe(12 * LANGUAGES.length);
    for (const title of taken) {
      expect(unmarked(title)).toBe('Fix login');
      expect(marked(title, NONE)).toBe('(Before rewind) Fix login');
    }
  });

  it('leaves alone a title that only speaks of it', () => {
    for (const title of [
      '備份（倒回前）',
      '倒回前的備份',
      '(Before rewinding) Fix',
      '（草稿 2）整理',
    ]) {
      expect(unmarked(title)).toBe(title);
    }
  });

  it('fits what the background service takes: 200 characters, none of them control ones', () => {
    const long = marked('😀'.repeat(300), NONE);
    expect(Array.from(long)).toHaveLength(200);
    // What is cut is the end of the title, never the mark.
    expect(long.startsWith('（倒回前）😀')).toBe(true);
    expect(long.endsWith('😀…')).toBe(true);
    const whole = '字'.repeat(200 - '（倒回前）'.length);
    expect(marked(whole, NONE)).toBe(`（倒回前）${whole}`);
    expect(marked(' two\nlines\u0007 ', NONE)).toBe('（倒回前）two lines');
  });
});
