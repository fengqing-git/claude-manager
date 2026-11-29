import { describe, expect, it } from 'vitest';
import { nestQuotes, tightenPunctuation, wrapperIn } from './quotes';

describe('quotes', () => {
  it('turn a title’s corner quotes into the inner ones only inside 「」', () => {
    // zh-TW and ja quote with 「」.
    expect(nestQuotes('登入頁加上「記住我」', '「')).toBe('登入頁加上『記住我』');
    expect(nestQuotes('『舊』與「新」', '「')).toBe('「舊」與『新』');
    expect(nestQuotes('Plain title', '「')).toBe('Plain title');
    // en and zh-CN quote with “”: the title stays as written.
    expect(nestQuotes('登入頁加上「記住我」', '“')).toBe('登入頁加上「記住我」');
    expect(nestQuotes('Add “remember me”', '“')).toBe('Add “remember me”');
  });

  it('find the quote a translated phrase wraps a title in', () => {
    expect(wrapperIn('「」驗收通過')).toBe('「');
    expect(wrapperIn('“” was accepted')).toBe('“');
    expect(wrapperIn('{title} は完了')).toBe('');
  });

  it('take out the spaces a sentence built from pieces leaves beside full-width marks', () => {
    expect(tightenPunctuation('把 Lucky「報表」 調到「高」 ，排在「首頁」 前面')).toBe(
      '把 Lucky「報表」調到「高」，排在「首頁」前面',
    );
    expect(tightenPunctuation('Moved “Report” to High')).toBe('Moved “Report” to High');
  });

  it('leave no doubled or leading space where a piece brings its own', () => {
    expect(tightenPunctuation('等待 3 個任務')).toBe('等待 3 個任務');
    expect(tightenPunctuation(' 2 個任務已經開始')).toBe('2 個任務已經開始');
    expect(tightenPunctuation('等  3 個任務')).toBe('等 3 個任務');
    expect(tightenPunctuation('「報表」、 2 個任務')).toBe('「報表」、2 個任務');
  });
});
