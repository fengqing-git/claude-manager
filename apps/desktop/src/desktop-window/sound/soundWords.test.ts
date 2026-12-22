import { describe, expect, it } from 'vitest';
import type { PageLanguage } from '../protocol';
import { loadSoundWords } from './soundWords';

describe('loadSoundWords', () => {
  it.each<[PageLanguage, string, string]>([
    ['zh-CN', '静音', '打开声音'],
    ['zh-TW', '靜音', '打開聲音'],
    ['ja', 'ミュート', 'ミュートを解除'],
    ['en', 'Mute', 'Turn sound on'],
  ])('has the button’s words in %s', async (language, mute, unmute) => {
    expect(await loadSoundWords(language)).toEqual({ mute, unmute });
  });
});
