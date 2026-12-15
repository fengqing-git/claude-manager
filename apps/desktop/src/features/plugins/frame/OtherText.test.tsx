import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import iconSource from '../installed/PluginIcon.tsx?raw';
import { OtherText } from './OtherText';
import textStyles from './OtherText.module.css?raw';
import noticeStyles from './PluginNotice.module.css?raw';

const rule = (css: string, name: string) =>
  css.match(new RegExp(`\\.${name} \\{([^}]*)\\}`))?.[1] ?? '';

describe('someone else’s words', () => {
  it('stay text, whatever they look like', () => {
    const words = '<img src=x onerror=alert(1)><b>bold</b>';
    const { container } = render(<OtherText>{words}</OtherText>);
    expect(container.textContent).toBe(words);
    expect(container.querySelector('img, b')).toBeNull();
  });

  it('are clipped to their box, so stacked marks cannot cover what is around them', () => {
    const otherText = rule(textStyles, 'otherText');
    expect(otherText).toContain('overflow: hidden');
    expect(otherText).toContain('white-space: nowrap');
    expect(otherText).toContain('unicode-bidi: isolate');
    expect(rule(noticeStyles, 'quote')).toContain('overflow: hidden');
    expect(rule(noticeStyles, 'quoteText')).toContain('overflow: hidden');
    expect(rule(noticeStyles, 'quoteText')).toContain('-webkit-line-clamp: 3');
  });
});

it('shows plugin icons through <img> alone, which runs nothing an SVG holds', () => {
  expect(iconSource).toContain('<img');
  for (const sink of ['dangerouslySetInnerHTML', 'innerHTML', '<svg', '<object', '<iframe']) {
    expect(iconSource.includes(sink), sink).toBe(false);
  }
});
