import { renderHook } from '@testing-library/react';
import { expect, it, vi } from 'vitest';

const SESSION = '3F2B8C1E-1111-4222-8333-444455556666';

/** The app opened anew: it knows only what this window's storage kept. */
async function openApp() {
  vi.resetModules();
  const { notePhone, forgetPhone, useWasOnPhone } = await import('./phoneSince');
  const wasOnPhone = (session: string) => renderHook(() => useWasOnPhone(session)).result.current;
  return { notePhone, forgetPhone, wasOnPhone };
}

it('still knows after the app opened again that a phone went on with a conversation', async () => {
  const first = await openApp();
  first.notePhone(SESSION);
  const second = await openApp();
  expect(second.wasOnPhone(SESSION.toLowerCase())).toBe(true);
  second.forgetPhone(SESSION);
  expect((await openApp()).wasOnPhone(SESSION)).toBe(false);
});

it('keeps only the latest hundred', async () => {
  const { notePhone } = await openApp();
  for (let each = 0; each <= 100; each += 1) notePhone(`session-${each}`);
  const { wasOnPhone } = await openApp();
  expect([wasOnPhone('session-0'), wasOnPhone('session-1')]).toEqual([false, true]);
});

it('starts with none where the storage holds something else', async () => {
  localStorage.setItem('cm:phone-since', '{"sessions":[');
  const { notePhone, wasOnPhone } = await openApp();
  expect(wasOnPhone(SESSION)).toBe(false);
  notePhone(SESSION);
  expect(wasOnPhone(SESSION)).toBe(true);
});
