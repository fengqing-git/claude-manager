import { afterEach, describe, expect, it, vi } from 'vitest';
import { hasClassicScrollbars, SCROLLBAR_PROBE_CLASS } from './scrollbars';

function scrollbarWidth(width: number) {
  vi.spyOn(HTMLElement.prototype, 'offsetWidth', 'get').mockReturnValue(100);
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(100 - width);
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('hasClassicScrollbars', () => {
  it('sees scrollbars that take room beside the content as classic', () => {
    scrollbarWidth(15);
    expect(hasClassicScrollbars()).toBe(true);
  });

  it('sees overlay scrollbars, which take none, as not classic', () => {
    scrollbarWidth(0);
    expect(hasClassicScrollbars()).toBe(false);
  });

  it('leaves nothing behind, and measures outside the app’s own scrollbar style', () => {
    let probeClass = '';
    vi.spyOn(HTMLElement.prototype, 'offsetWidth', 'get').mockImplementation(function (
      this: HTMLElement,
    ) {
      probeClass = this.className;
      return 100;
    });
    hasClassicScrollbars();
    expect(probeClass).toBe(SCROLLBAR_PROBE_CLASS);
    expect(document.querySelector(`.${SCROLLBAR_PROBE_CLASS}`)).toBeNull();
  });
});
