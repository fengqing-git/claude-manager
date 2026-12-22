import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { encodeSound } from '../harness/soundEncoder';
import { FakeAudioContext, FakeAudioWorkletNode, stubAudio } from './fakeAudio';
import { SOUND_PROCESSOR } from './soundMessages';
import { SoundPlayer } from './soundPlayer';

const FRAMES = 960;

/** The 20 ms of sound with that number. */
const chunk = (number: number) => encodeSound(number * FRAMES, new Int16Array(2 * FRAMES));

function setup() {
  const report = vi.fn();
  const warn = vi.fn();
  return { player: new SoundPlayer({ report, warn }), report, warn };
}

/** Sound for that long, as Linux sends it; the numbers go on from `first`. */
async function sound(player: SoundPlayer, milliseconds: number, first = 0): Promise<void> {
  for (let number = 0; number < milliseconds / 20; number++) {
    player.play(chunk(first + number));
    await vi.advanceTimersByTimeAsync(20);
  }
}

const settle = () => vi.advanceTimersByTimeAsync(0);
const context = () => FakeAudioContext.all.at(-1) as FakeAudioContext;
const node = () => FakeAudioWorkletNode.all.at(-1) as FakeAudioWorkletNode;

describe('SoundPlayer', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    stubAudio();
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it('asks for the loudspeaker with the first sound, not before', async () => {
    const { player, warn } = setup();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(FakeAudioContext.all).toHaveLength(0);

    player.play(chunk(0));
    await settle();
    expect(FakeAudioContext.all).toHaveLength(1);
    expect(context().options).toEqual({ sampleRate: 48_000, latencyHint: 'interactive' });
    expect(context().state).toBe('running');
    expect(context().audioWorklet.addModule).toHaveBeenCalledWith(
      expect.stringContaining('soundProcessor'),
    );
    expect(node().name).toBe(SOUND_PROCESSOR);
    expect(node().options).toMatchObject({ numberOfInputs: 0, outputChannelCount: [2] });
    expect(node().connect).toHaveBeenCalledWith(context().destination);
    expect(warn).not.toHaveBeenCalled();
  });

  it('hands every chunk on as it is, those from before the script loaded first', async () => {
    let loaded = () => {};
    FakeAudioContext.addModule = () =>
      new Promise((resolve) => {
        loaded = resolve;
      });
    const { player } = setup();
    const chunks = Array.from({ length: 30 }, (_, number) => chunk(number));
    for (const buffer of chunks) player.play(buffer);
    await settle();
    expect(FakeAudioWorkletNode.all).toHaveLength(0);
    loaded();
    await settle();
    player.play(chunk(30));
    const { calls } = node().port.postMessage.mock;
    // Half a second of them waited, the newest.
    expect(calls).toHaveLength(26);
    expect(calls[0]).toEqual([chunks[5], [chunks[5]]]);
    expect(calls[24]?.[0]).toBe(chunks[29]);
  });

  it('reports how far the sound came at once, then five times a second', async () => {
    const { player, report } = setup();
    player.play(chunk(0));
    expect(report.mock.calls).toEqual([[FRAMES, 130]]);
    await settle();
    node().port.onmessage?.({ data: 7_200 });
    await sound(player, 980, 1);
    expect(report.mock.calls.length).toBeGreaterThan(4);
    expect(report.mock.calls.length).toBeLessThan(7);
    await vi.advanceTimersByTimeAsync(1_000);
    // The last sound too, although nothing came after it.
    expect(report).toHaveBeenLastCalledWith(50 * FRAMES, 180);

    const { length } = report.mock.calls;
    player.play(chunk(200));
    expect(report).toHaveBeenCalledTimes(length + 1);
    expect(report).toHaveBeenLastCalledWith(201 * FRAMES, 180);
  });

  it('never says more than two seconds', async () => {
    const { player, report } = setup();
    player.play(chunk(0));
    await settle();
    node().port.onmessage?.({ data: 1_000_000 });
    await vi.advanceTimersByTimeAsync(1_000);
    player.play(chunk(1));
    expect(report).toHaveBeenLastCalledWith(2 * FRAMES, 2_000);
  });

  it('plays nothing while muted, and reports all the same', async () => {
    const { player, report } = setup();
    await sound(player, 100);
    player.setMuted(true);
    expect(node().port.postMessage).toHaveBeenLastCalledWith('hush');
    const { length } = node().port.postMessage.mock.calls;
    await sound(player, 1_000, 5);
    expect(node().port.postMessage).toHaveBeenCalledTimes(length);
    expect(report).toHaveBeenLastCalledWith(expect.any(Number), 130);
    expect(report.mock.calls.at(-1)?.[0]).toBeGreaterThan(40 * FRAMES);

    player.setMuted(false);
    player.play(chunk(55));
    expect(node().port.postMessage).toHaveBeenCalledTimes(length + 1);
  });

  it('asks for no loudspeaker while it is muted from the start', async () => {
    const { player } = setup();
    player.setMuted(true);
    await sound(player, 100);
    expect(FakeAudioContext.all).toHaveLength(0);
  });

  it('lets go of the loudspeaker in a pause and of everything in a long one', async () => {
    const { player } = setup();
    await sound(player, 10_000);
    const first = context();
    expect(first.suspend).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(3_100);
    expect(first.state).toBe('suspended');

    await sound(player, 1_000, 1_000);
    expect(first.state).toBe('running');
    await vi.advanceTimersByTimeAsync(3_100);
    expect(first.state).toBe('suspended');
    expect(first.close).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(60_000);
    expect(first.state).toBe('closed');
    expect(node().disconnect).toHaveBeenCalled();

    player.play(chunk(9_000));
    await settle();
    expect(FakeAudioContext.all).toHaveLength(2);
    expect(context().state).toBe('running');
  });

  it('starts with the next click or key where the browser wants one first', async () => {
    FakeAudioContext.isAllowed = false;
    const { player, warn } = setup();
    await sound(player, 5_000);
    // It is asked for once a second, not with each chunk.
    expect(context().resume.mock.calls.length).toBeLessThan(8);
    expect(context().state).toBe('suspended');

    FakeAudioContext.isAllowed = true;
    window.dispatchEvent(new Event('pointerdown'));
    await settle();
    expect(context().state).toBe('running');
    const { length } = context().resume.mock.calls;
    window.dispatchEvent(new Event('keydown'));
    expect(context().resume).toHaveBeenCalledTimes(length);
    expect(warn).not.toHaveBeenCalled();
  });

  it('leaves a resting loudspeaker alone whatever the person does', async () => {
    const { player } = setup();
    player.play(chunk(0));
    await vi.advanceTimersByTimeAsync(3_500);
    window.dispatchEvent(new Event('pointerdown'));
    await settle();
    expect(context().state).toBe('suspended');
  });

  it('goes on without sound where there is none, and tries again now and then', async () => {
    vi.stubGlobal(
      'AudioContext',
      class {
        constructor() {
          throw new Error('no audio here');
        }
      },
    );
    const { player, report, warn } = setup();
    await sound(player, 5_000);
    expect(warn).toHaveBeenCalledTimes(1);
    expect(report.mock.calls.length).toBeGreaterThan(20);

    vi.stubGlobal('AudioContext', FakeAudioContext);
    await sound(player, 6_000, 250);
    expect(FakeAudioContext.all).toHaveLength(1);
    expect(context().state).toBe('running');
  });

  it('gives the loudspeaker back when the script does not load or breaks', async () => {
    FakeAudioContext.addModule = async () => {
      throw new Error('no such file');
    };
    const { player, warn } = setup();
    await sound(player, 100);
    expect(warn).toHaveBeenCalledTimes(1);
    expect(context().state).toBe('closed');
    expect(FakeAudioContext.all).toHaveLength(1);

    FakeAudioContext.addModule = async () => {};
    await vi.advanceTimersByTimeAsync(10_000);
    await sound(player, 100, 600);
    expect(context().state).toBe('running');
    node().onprocessorerror?.(new Event('processorerror'));
    expect(warn).toHaveBeenCalledTimes(2);
    expect(context().state).toBe('closed');
  });

  it('refuses what is no sound', () => {
    const { player, report, warn } = setup();
    player.play({ type: 'sound' });
    player.play(new ArrayBuffer(9));
    expect(warn).toHaveBeenCalledTimes(2);
    expect(report).not.toHaveBeenCalled();
    expect(FakeAudioContext.all).toHaveLength(0);
  });
});
