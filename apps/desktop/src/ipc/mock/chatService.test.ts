import { describe, expect, it } from 'vitest';
import { engineSwitchOf } from '@/features/claudeChat/viewer/engineSwitch';
import { engineRefusalOf, isChatUnsupported } from '../chat';
import type { ChatEnginePreference } from '../types';
import { createMockConnection } from './index';

const HELLO = { protocol: 1, capabilities: ['terminal' as const] };

async function engineWith(state: 'off' | 'paused' | 'on', preference?: ChatEnginePreference) {
  const { client, scenarios, dispose } = createMockConnection({ live: false, latency: 0 });
  scenarios.chatEngine(state);
  if (preference) await client.call('prefs.update', { chatEngine: preference });
  const answer = await client.call('chat.hello', HELLO);
  const refusal = await client
    .call('chat.start', { instance: 'i', folder: '/work', key: 'k' })
    .then(
      () => null,
      (error: unknown) => error,
    );
  dispose();
  return { answer, refusal };
}

describe('the mock’s new conversation engine', () => {
  it('decides as the daemon does: the person’s 「舊方式」, the server, the person’s 「新方式」, the build', async () => {
    const cases: [Parameters<typeof engineWith>, unknown][] = [
      [['off'], { isOn: false }],
      [['off', 'daemon'], { isOn: true, reason: 'preference' }],
      [['off', 'app'], { isOn: false, reason: 'preference' }],
      [['on'], { isOn: true, reason: 'build' }],
      [['on', 'app'], { isOn: false, reason: 'preference' }],
      [['paused'], { isOn: false, reason: 'server' }],
      [['paused', 'daemon'], { isOn: false, reason: 'server' }],
      [['paused', 'app'], { isOn: false, reason: 'preference' }],
    ];
    for (const [given, engine] of cases) {
      const { answer } = await engineWith(...given);
      expect(answer.engine, given.join(' ')).toEqual(engine);
      // A daemon that runs desktop tabs: what it says is what a tab starting now runs on.
      expect(engineSwitchOf(answer).isOn, given.join(' ')).toBe((engine as { isOn: boolean }).isOn);
    }
  });

  it('refuses `chat.start` as off, as paused, or, when on, as a chat service it has not', async () => {
    const off = await engineWith('off');
    expect(engineRefusalOf(off.refusal)).toBe('engineOff');
    const chosenOff = await engineWith('on', 'app');
    expect(engineRefusalOf(chosenOff.refusal)).toBe('engineOff');
    const paused = await engineWith('paused', 'daemon');
    expect(engineRefusalOf(paused.refusal)).toBe('enginePaused');
    const on = await engineWith('on');
    expect(engineRefusalOf(on.refusal)).toBeNull();
    for (const { refusal } of [off, chosenOff, paused, on]) {
      // Every one of them leaves the tab to the app's own engine.
      expect(isChatUnsupported(refusal)).toBe(true);
    }
  });

  it('switches at once: the next `chat.hello` says what the developer page picked', async () => {
    const { client, scenarios, dispose } = createMockConnection({ live: false, latency: 0 });
    expect((await client.call('chat.hello', HELLO)).engine).toEqual({ isOn: false });
    scenarios.chatEngine('on');
    expect((await client.call('chat.hello', HELLO)).engine).toEqual({
      isOn: true,
      reason: 'build',
    });
    scenarios.chatEngine('paused');
    expect((await client.call('chat.hello', HELLO)).engine).toEqual({
      isOn: false,
      reason: 'server',
    });
    dispose();
  });
});
