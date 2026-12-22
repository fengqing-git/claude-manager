import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { UNSEEN } from '@/lib/pageVisibility';
import { pretendWindowShown } from '@/test/fixtures';
import { SHOWN_EVENT } from './capsuleShell';
import { markUnseenCapsule } from './capsuleSight';

const root = document.createElement('div');
const isUnseen = () => root.hasAttribute(UNSEEN);

/** What the shell runs in the page as it shows or hides the window (voice/overlay/appear.rs). */
function shellShows(isShown: boolean) {
  window.__cmCapsuleShown = isShown;
  window.dispatchEvent(new CustomEvent(SHOWN_EVENT, { detail: isShown }));
}

/** What the webview itself says on a Mac when its window is put away or back. */
function setPageShown(isShown: boolean) {
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue(isShown ? 'visible' : 'hidden');
  document.dispatchEvent(new Event('visibilitychange'));
}

afterEach(() => {
  root.removeAttribute(UNSEEN);
  delete window.__cmCapsuleShown;
});

describe('markUnseenCapsule in the shell', () => {
  beforeEach(() => {
    Object.assign(window, { __TAURI_INTERNALS__: {} });
  });

  afterEach(() => {
    delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
  });

  it('waits whenever the shell hides the window, though the page on Windows stays visible', () => {
    const stop = markUnseenCapsule(root);
    expect(isUnseen()).toBe(true);
    shellShows(true);
    expect(isUnseen()).toBe(false);
    shellShows(false);
    expect(document.visibilityState).toBe('visible');
    expect(isUnseen()).toBe(true);
    shellShows(true);
    expect(isUnseen()).toBe(false);
    stop();
  });

  it('starts from what the shell said before the page listened', () => {
    window.__cmCapsuleShown = true;
    const stop = markUnseenCapsule(root);
    expect(isUnseen()).toBe(false);
    stop();
  });

  it.each([
    { said: 'the page', setShown: setPageShown },
    { said: 'the Windows shell', setShown: pretendWindowShown },
  ])('waits while $said says that the window is hidden', ({ setShown }) => {
    window.__cmCapsuleShown = true;
    const stop = markUnseenCapsule(root);
    setShown(false);
    expect(isUnseen()).toBe(true);
    setShown(true);
    expect(isUnseen()).toBe(false);
    stop();
  });

  it('follows nothing once stopped', () => {
    window.__cmCapsuleShown = true;
    markUnseenCapsule(root)();
    shellShows(false);
    pretendWindowShown(false);
    expect(isUnseen()).toBe(false);
  });
});

describe('markUnseenCapsule in a browser preview', () => {
  it('moves without a shell to say that the window shows', () => {
    const stop = markUnseenCapsule(root);
    expect(isUnseen()).toBe(false);
    stop();
  });
});
