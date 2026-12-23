import { describe, expect, it } from 'vitest';
import { textRanges } from './useFindHighlights';

function drawn(html: string): HTMLElement {
  const box = document.createElement('div');
  box.innerHTML = html;
  return box;
}

describe('textRanges', () => {
  it('marks a match in the text itself, not where a line above repeats it', () => {
    const box = drawn(
      '<span data-find-skip="">Error: no such file</span><pre>one\nError: no such file</pre>',
    );
    const ranges = textRanges(box, 'a', 'error');
    expect(ranges).toHaveLength(1);
    expect(ranges[0]?.startContainer.parentElement?.tagName).toBe('PRE');
  });

  it('leaves out the parts another item draws', () => {
    const box = drawn('<p>needle</p><div data-item-id="b">needle</div>');
    expect(textRanges(box, 'a', 'needle')).toHaveLength(1);
  });
});
