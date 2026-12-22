import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { encodeSound } from '../harness/soundEncoder';
import type { SoundMessage } from '../protocol';
import { FakeAudioContext, FakeAudioWorkletNode, stubAudio } from './fakeAudio';
import { type SoundHost, WindowSound } from './windowSound';

const SAID: SoundMessage = {
  type: 'sound',
  audible: true,
  muted: false,
  language: 'en',
  platform: 'macos',
};

const chunk = (number: number) => encodeSound(number * 960, new Int16Array(1_920));

/** A window whose shell answers every call but the one `refused`. */
function setup(refused?: keyof SoundHost) {
  let onSound: (message: unknown) => void = () => {};
  const answer = (call: keyof SoundHost) => {
    if (call === refused) throw new Error('refused');
  };
  const host = {
    attach: vi.fn(async (listener: (message: unknown) => void) => {
      answer('attach');
      onSound = listener;
    }),
    report: vi.fn(async (_position: number, _delayMs: number) => answer('report')),
    mute: vi.fn(async (_isMuted: boolean) => answer('mute')),
  } satisfies SoundHost;
  const button = document.createElement('button');
  button.hidden = true;
  document.body.append(button);
  const warn = vi.fn();
  const sound = new WindowSound({
    host,
    platform: 'macos',
    app: 'chrome',
    button,
    loadWords: async () => ({ mute: 'Mute', unmute: 'Turn sound on' }),
    warn,
  });
  sound.setTopInset(28);
  return { sound, host, button, warn, play: (number: number) => onSound(chunk(number)) };
}

const settle = () => vi.advanceTimersByTimeAsync(0);
const played = () => FakeAudioWorkletNode.all.at(-1)?.port.postMessage.mock.calls ?? [];

describe('WindowSound', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    stubAudio();
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    document.body.replaceChildren();
  });

  it('plays on when the shell does not want to know how far it came', async () => {
    const { play, warn } = setup('report');
    play(0);
    play(1);
    await settle();
    expect(played()).toHaveLength(2);
    expect(warn).toHaveBeenCalledTimes(1);
  });

  it('plays what the shell sends and tells it how far that came', async () => {
    const { host, play } = setup();
    expect(host.attach).toHaveBeenCalledTimes(1);
    play(0);
    await settle();
    expect(played()).toHaveLength(1);
    expect(host.report).toHaveBeenCalledWith(960, 130);
  });

  it('is muted by the button at once, and heard again by it', async () => {
    const { sound, host, button, play } = setup();
    sound.show(SAID);
    play(0);
    await settle();
    button.click();
    expect(host.mute.mock.calls).toEqual([[true]]);
    expect(button.dataset.sound).toBe('off');
    expect(played().at(-1)).toEqual(['hush']);
    // Sound that was still on its way.
    play(1);
    expect(played()).toHaveLength(2);

    button.click();
    expect(host.mute.mock.calls).toEqual([[true], [false]]);
    expect(button.dataset.sound).toBe('none');
    play(2);
    expect(played()).toHaveLength(3);
  });

  it('follows the button of another window', () => {
    const { sound, host, button, play } = setup();
    sound.show({ ...SAID, audible: false, muted: true });
    play(0);
    expect(button.dataset.sound).toBe('off');
    expect(FakeAudioContext.all).toHaveLength(0);
    expect(host.mute).not.toHaveBeenCalled();
  });

  it('goes back when the shell does not take the button', async () => {
    const { sound, button, warn } = setup('mute');
    sound.show(SAID);
    button.click();
    expect(button.dataset.sound).toBe('off');
    await settle();
    expect(button.dataset.sound).toBe('on');
    expect(warn).toHaveBeenCalledTimes(1);
  });

  it('keeps what the shell says meanwhile', async () => {
    const { sound, button } = setup('mute');
    sound.show(SAID);
    button.click();
    sound.show({ ...SAID, audible: false });
    await settle();
    expect(button.dataset.sound).toBe('none');
  });

  it('is no trouble with a shell that has no sound', async () => {
    const { button, warn } = setup('attach');
    await settle();
    expect(warn).toHaveBeenCalledTimes(1);
    expect(button.hidden).toBe(true);
    button.click();
    expect(FakeAudioContext.all).toHaveLength(0);
  });

  it('shows no button where the shell never speaks of sound, as in a linked window', async () => {
    const { button } = setup();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(button.hidden).toBe(true);
  });

  it('takes the button’s ink from the pixels under it', () => {
    const { sound, button } = setup();
    const frame = { id: 1, serial: 1, scale: 1, width: 64, height: 9, rects: [] };
    const rect = { x: 0, y: 0, width: 64, height: 1, len: 0 };
    sound.see(frame, rect, new Uint8Array(256).fill(255));
    expect(button.dataset.ink).toBe('dark');
    sound.see(frame, { ...rect, y: 3 }, new Uint8Array(256));
    expect(button.dataset.ink).toBe('dark');
    sound.see(frame, rect, new Uint8Array(256));
    expect(button.dataset.ink).toBe('light');
  });

  it('plays on from wherever Linux is when the window is opened again', async () => {
    const first = setup();
    first.play(0);
    await settle();
    // The page is gone with its window; the app in Linux went on meanwhile.
    const second = setup();
    second.play(90_000);
    await settle();
    expect(second.host.report).toHaveBeenCalledWith(90_001 * 960, 130);
    expect(played()).toHaveLength(1);
  });
});
