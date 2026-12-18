import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Connection, LinkedWindowInfo } from '@/ipc/client';
import { desktopAppFor } from '@/ipc/desktopApp';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import type { DaemonEvent } from '@/ipc/types';
import { linkedConnection } from './linkedConnection';

const LINKED: LinkedWindowInfo = { ...mockLinkedWindow(), appearance: 'dark', language: 'ja' };

/** What this computer's own look, language and first run are in a linked window. */
const OWN = {
  appearance: 'dark',
  language: 'ja',
  onboardingDone: true,
  conversationSyncIntroduced: true,
};

let other: MockConnection;
let shown: Connection;

beforeEach(() => {
  other = createMockConnection({ live: false, latency: 0 });
  shown = linkedConnection(other, LINKED);
});

afterEach(() => other.dispose());

/** As WebKit and WebView2 tell whether the person pressed something a moment ago. */
function pressedJustNow(isActive: boolean) {
  Object.defineProperty(navigator, 'userActivation', {
    configurable: true,
    value: { isActive, hasBeenActive: true },
  });
}

describe('a linked window’s connection', () => {
  it('keeps this computer’s look and language, whatever the other one says', async () => {
    await other.client.call('prefs.update', {
      appearance: 'light',
      language: 'en',
      onboardingDone: false,
    });
    expect(await shown.client.call('prefs.get', null)).toMatchObject(OWN);
    const { preferences } = await shown.client.call('system.snapshot', null);
    expect(preferences).toMatchObject(OWN);
    expect(preferences.voice.enabled).toBe(false);
  });

  it('changes the other computer’s settings, and shows its own look in the answer', async () => {
    const answer = await shown.client.call('prefs.update', { idleStopMinutes: 45 });
    expect(answer).toMatchObject({ ...OWN, idleStopMinutes: 45 });
    expect((await other.client.call('prefs.get', null)).idleStopMinutes).toBe(45);
  });

  it('keeps them when the other computer says they changed', async () => {
    const heard: DaemonEvent[] = [];
    const stop = shown.client.subscribe((event) => heard.push(event));
    await other.client.call('prefs.update', { appearance: 'light', language: 'en' });
    await vi.waitFor(() =>
      expect(heard.some((event) => event.event === 'prefs.changed')).toBe(true),
    );
    for (const event of heard) {
      if (event.event === 'prefs.changed') expect(event.data).toMatchObject(OWN);
      if (event.event === 'snapshot') expect(event.data.preferences).toMatchObject(OWN);
    }
    stop();
  });

  it('never tells of the other computer’s updates', async () => {
    const heard: string[] = [];
    const stop = shown.client.subscribe((event) => heard.push(event.event));
    other.scenarios.appUpdate('required');
    expect((await other.client.call('update.status', null)).required).toBe(true);
    const { current } = await other.client.call('update.status', null);
    expect(await shown.client.call('update.status', null)).toEqual({
      current,
      required: false,
      state: { kind: 'idle' },
    });
    expect(heard).not.toContain('update.changed');
    stop();
  });

  it('copies and opens addresses only right after the person pressed something', async () => {
    const copy = vi.spyOn(other.host, 'copyText').mockResolvedValue();
    const open = vi.spyOn(other.host, 'openExternal').mockResolvedValue();
    const own = linkedConnection(other, LINKED).host;

    pressedJustNow(false);
    await expect(own.copyText('rm -rf ~')).rejects.toMatchObject({
      apiError: { code: 'invalid_request' },
    });
    await expect(own.openExternal('https://example.com/')).rejects.toMatchObject({
      apiError: { code: 'invalid_request' },
    });
    // Nor where the page can't tell.
    Reflect.deleteProperty(navigator, 'userActivation');
    await expect(own.copyText('rm -rf ~')).rejects.toBeInstanceOf(Error);
    expect(copy).not.toHaveBeenCalled();
    expect(open).not.toHaveBeenCalled();

    pressedJustNow(true);
    await own.copyText('hello');
    await own.openExternal('https://example.com/');
    expect(copy).toHaveBeenCalledWith('hello');
    expect(open).toHaveBeenCalledWith('https://example.com/');
    Reflect.deleteProperty(navigator, 'userActivation');
  });

  it('opens the accounts’ desktop apps as the app does', () => {
    expect(desktopAppFor(shown.host)).toBe(desktopAppFor(other.host));
  });
});
