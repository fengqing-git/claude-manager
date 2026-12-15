import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { pretendPlatform } from '@/test/fixtures';
import { INACTIVE, markUnseenPage, UNSEEN, usePageActive, usePageSeen } from './pageVisibility';

function setFocused(isFocused: boolean) {
  vi.spyOn(document, 'hasFocus').mockReturnValue(isFocused);
  window.dispatchEvent(new FocusEvent(isFocused ? 'focus' : 'blur'));
}

function setHidden(isHidden: boolean) {
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue(isHidden ? 'hidden' : 'visible');
  document.dispatchEvent(new Event('visibilitychange'));
}

const root = document.createElement('div');
const marks = () => ({ unseen: root.hasAttribute(UNSEEN), inactive: root.hasAttribute(INACTIVE) });

afterEach(() => {
  root.removeAttribute(UNSEEN);
  root.removeAttribute(INACTIVE);
  vi.restoreAllMocks();
});

describe('markUnseenPage', () => {
  it('keeps a window behind another app seen, and only marks it inactive', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const stop = markUnseenPage(root);
    expect(marks()).toEqual({ unseen: false, inactive: false });
    setFocused(false);
    expect(marks()).toEqual({ unseen: false, inactive: true });
    setFocused(true);
    expect(marks()).toEqual({ unseen: false, inactive: false });
    stop();
  });

  it('marks the root unseen and inactive while the window is hidden', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const stop = markUnseenPage(root);
    setHidden(true);
    expect(marks()).toEqual({ unseen: true, inactive: true });
    setHidden(false);
    expect(marks()).toEqual({ unseen: false, inactive: false });
    stop();
  });

  it('starts inactive but seen in a window that is already behind another', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    const stop = markUnseenPage(root);
    expect(marks()).toEqual({ unseen: false, inactive: true });
    stop();
  });

  it('follows nothing once stopped', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    markUnseenPage(root)();
    setFocused(false);
    setHidden(true);
    expect(marks()).toEqual({ unseen: false, inactive: false });
  });
});

describe('usePageSeen', () => {
  it('stays seen behind another app and turns unseen only while hidden', () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const { result } = renderHook(() => usePageSeen());
    expect(result.current).toBe(true);
    act(() => setFocused(false));
    expect(result.current).toBe(true);
    act(() => setHidden(true));
    expect(result.current).toBe(false);
    act(() => setHidden(false));
    expect(result.current).toBe(true);
  });
});

describe('a window that loses the focus but stays visible', () => {
  /** What the hooks and the root say in front, behind another app, and in front again. */
  function around() {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const { result } = renderHook(() => ({ isSeen: usePageSeen(), isActive: usePageActive() }));
    const stop = markUnseenPage(root);
    const told = [{ ...result.current, ...marks() }];
    for (const isFocused of [false, true]) {
      act(() => setFocused(isFocused));
      told.push({ ...result.current, ...marks() });
    }
    stop();
    return told;
  }
  const inFront = { isSeen: true, isActive: true, unseen: false, inactive: false };

  it('counts as unseen on Windows, where a minimized window may never turn hidden', () => {
    pretendPlatform('windows');
    const behind = { isSeen: false, isActive: false, unseen: true, inactive: true };
    expect(around()).toEqual([inFront, behind, inFront]);
  });

  it('stays seen on a Mac, only no longer in front', () => {
    pretendPlatform('mac');
    const behind = { isSeen: true, isActive: false, unseen: false, inactive: true };
    expect(around()).toEqual([inFront, behind, inFront]);
  });
});
