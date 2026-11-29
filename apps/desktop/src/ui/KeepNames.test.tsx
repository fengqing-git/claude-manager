import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { joinSentences, KeepNames, Sentences, splitNames } from './KeepNames';

/** What is kept whole, as rendered. */
function names(container: HTMLElement) {
  return Array.from(container.querySelectorAll('span'), (span) => span.textContent);
}

describe('KeepNames', () => {
  it('keeps each quoted name whole and leaves the rest to wrap', () => {
    expect(splitNames('這個選項也在「設定 › 進階」。')).toEqual([
      { text: '這個選項也在', isName: false },
      { text: '「設定 › 進階」', isName: true },
      { text: '。', isName: false },
    ]);
    expect(splitNames('它就是「進階」裡的「新版對話引擎（測試中）」')).toEqual([
      { text: '它就是', isName: false },
      { text: '「進階」', isName: true },
      { text: '裡的', isName: false },
      { text: '「新版對話引擎（測試中）」', isName: true },
    ]);
    expect(splitNames('这个选项也在“设置 › 高级”中。')[1]).toEqual({
      text: '“设置 › 高级”',
      isName: true,
    });
    expect(splitNames('No names here.')).toEqual([{ text: 'No names here.', isName: false }]);
  });

  it('draws a name as one unbreakable span inside the sentence', () => {
    const { container } = render(
      <p>
        <KeepNames text="この設定は「設定 › 詳細」にもあります。" />
      </p>,
    );
    expect(container.textContent).toBe('この設定は「設定 › 詳細」にもあります。');
    expect(names(container)).toEqual(['「設定 › 詳細」']);
  });

  it('runs sentences on as one paragraph, a space only where the language puts one', () => {
    const cjk = render(
      <p>
        <Sentences lines={['打開後才會用它。', '這個選項也在「設定 › 進階」。']} />
      </p>,
    );
    expect(cjk.container.textContent).toBe('打開後才會用它。這個選項也在「設定 › 進階」。');
    const latin = render(
      <p>
        <Sentences lines={['Only new tabs use it.', 'It’s also in Settings › Advanced.']} />
      </p>,
    );
    expect(latin.container.textContent).toBe(
      'Only new tabs use it. It’s also in Settings › Advanced.',
    );
    expect(joinSentences(['打開後才會用它。', '這個選項也在「設定 › 進階」。'])).toBe(
      cjk.container.textContent,
    );
    expect(joinSentences(['Only new tabs use it.', 'It’s also in Settings › Advanced.'])).toBe(
      latin.container.textContent,
    );
  });
});
