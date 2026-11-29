import { afterEach, describe, expect, it, vi } from 'vitest';
import { markUnseenPage, UNSEEN } from './pageVisibility';

function setFocused(isFocused: boolean) {
  vi.spyOn(document, 'hasFocus').mockReturnValue(isFocused);
  window.dispatchEvent(new FocusEvent(isFocused ? 'focus' : 'blur'));
}

function setHidden(isHidden: boolean) {
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue(isHidden ? 'hidden' : 'visible');
  document.dispatchEvent(new Event('visibilitychange'));
}

const root = document.createElement('div');

afterEach(() => {
  root.removeAttribute(UNSEEN);
});

describe('markUnseenPage', () => {
  it('marks the root while the window is behind another, and clears it in front', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const stop = markUnseenPage(root);
    expect(root.hasAttribute(UNSEEN)).toBe(false);
    setFocused(false);
    expect(root.hasAttribute(UNSEEN)).toBe(true);
    setFocused(true);
    expect(root.hasAttribute(UNSEEN)).toBe(false);
    stop();
  });

  it('marks the root while the window is hidden', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const stop = markUnseenPage(root);
    setHidden(true);
    expect(root.hasAttribute(UNSEEN)).toBe(true);
    setHidden(false);
    expect(root.hasAttribute(UNSEEN)).toBe(false);
    stop();
  });

  it('starts marked in a window that is already behind another', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    const stop = markUnseenPage(root);
    expect(root.hasAttribute(UNSEEN)).toBe(true);
    stop();
  });

  it('follows nothing once stopped', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    markUnseenPage(root)();
    setFocused(false);
    expect(root.hasAttribute(UNSEEN)).toBe(false);
  });
});
