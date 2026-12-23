import { describe, expect, it } from 'vitest';
import { closeUp, nestQuotes, spacedName, tightenPunctuation, wrapperIn } from './quotes';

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

  it('set a Latin name apart from the characters around it, and no other', () => {
    const said = (name: string) => tightenPunctuation(`等${spacedName(name)}有空`);
    expect(said('前端')).toBe('等前端有空');
    expect(said('Codex')).toBe('等 Codex 有空');
    expect(tightenPunctuation(`${spacedName('Codex')}，好`)).toBe('Codex，好');
  });

  it('close a sentence up around words of ours, and leave what is inside them alone', () => {
    const said = (words: string) => closeUp(`等 ${words} 跑完`, words);
    expect(said('背景指令')).toBe('等背景指令跑完');
    expect(said('2 個背景指令')).toBe('等 2 個背景指令跑完');
    expect(said('python3（数 a 与 「b」）')).toBe('等 python3（数 a 与 「b」）跑完');
    expect(said('pnpm build')).toBe('等 pnpm build 跑完');
    expect(closeUp('Waited for 2 commands today', '2 commands')).toBe(
      'Waited for 2 commands today',
    );
    expect(closeUp('没有它', '背景')).toBe('没有它');
  });
});
