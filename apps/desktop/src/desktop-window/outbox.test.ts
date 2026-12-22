import { describe, expect, it, vi } from 'vitest';
import { type InputHost, Outbox } from './outbox';
import { type InputMessage, LIMITS, type PointerMotion, type PointerPoint } from './protocol';

function recordingHost() {
  const calls: (InputMessage[] | string)[] = [];
  let release: (() => void) | null = null;
  const host = {
    isSlow: false as boolean,
    input: vi.fn(async (events: InputMessage[]) => {
      calls.push(structuredClone(events));
      if (host.isSlow) await new Promise<void>((resolve) => (release = resolve));
    }),
    paste: vi.fn(async (_isPlain: boolean) => {
      calls.push('paste');
    }),
    windowCommand: vi.fn(async (command: string) => {
      calls.push(command);
    }),
  } satisfies InputHost & { isSlow: boolean };
  return { host, calls, release: () => release?.() };
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

function moved(id: number, x: number, y: number, time: number): PointerMotion {
  return { type: 'pointer_motion', id, x, y, time };
}

/** What Linux is given of a mouse that sends `rate` points a second, gathered `frames` times. */
async function points(rate: number, frames: number, seconds: number): Promise<PointerPoint[]> {
  const { host, calls } = recordingHost();
  const outbox = new Outbox(host);
  let frame = 1;
  for (let index = 0; index < rate * seconds; index++) {
    const time = (index * 1000) / rate;
    if (time >= (frame * 1000) / frames) {
      await flush();
      frame += 1;
    }
    outbox.input(moved(1, index, 0, time));
  }
  await flush();
  return (calls as PointerMotion[][])
    .flat()
    .flatMap(({ x, y, time, trail = [] }) => [...trail, { x, y, time }]);
}

describe('Outbox', () => {
  it('sends what arrives in one task as one call, in order', async () => {
    const { host, calls } = recordingHost();
    const outbox = new Outbox(host);
    outbox.input({ type: 'key', code: 30, pressed: true });
    outbox.input({ type: 'key', code: 30, pressed: false });
    await flush();
    expect(calls).toEqual([
      [
        { type: 'key', code: 30, pressed: true },
        { type: 'key', code: 30, pressed: false },
      ],
    ]);
  });

  it('gathers pointer motion into one trail and adds up scrolling', async () => {
    const { host, calls } = recordingHost();
    const outbox = new Outbox(host);
    outbox.input(moved(1, 1, 1, 100));
    outbox.input(moved(1, 2, 4, 108));
    outbox.input(moved(1, 5, 6, 116));
    outbox.input({ type: 'scroll', id: 1, dx: 0, dy: 3, discrete: false });
    outbox.input({ type: 'scroll', id: 1, dx: 1, dy: 4, discrete: false });
    outbox.input({ type: 'scroll', id: 1, dx: 0, dy: 100, discrete: true });
    await flush();
    expect(calls).toEqual([
      [
        {
          ...moved(1, 5, 6, 116),
          trail: [
            { x: 1, y: 1, time: 100 },
            { x: 2, y: 4, time: 108 },
          ],
        },
        { type: 'scroll', id: 1, dx: 1, dy: 7, discrete: false },
        { type: 'scroll', id: 1, dx: 0, dy: 100, discrete: true },
      ],
    ]);
  });

  it('gives Linux every point of an ordinary mouse, frame after frame', async () => {
    const given = await points(125, 60, 1);
    expect(given).toHaveLength(125);
    expect(given.map((point) => point.x)).toEqual(Array.from({ length: 125 }, (_, x) => x));
  });

  it('thins a mouse of a thousand points a second evenly, to real points only', async () => {
    const given = await points(1000, 60, 1);
    expect(given.length).toBeGreaterThan(110);
    expect(given.length).toBeLessThanOrEqual(130);
    expect(given.every((point) => point.x === point.time)).toBe(true);
    const gaps = given.slice(1).map((point, index) => point.time - (given[index]?.time ?? 0));
    expect(Math.min(...gaps)).toBeGreaterThanOrEqual(7);
    expect(Math.max(...gaps)).toBeLessThanOrEqual(10);
  });

  it('keeps an even trail of what a shell that hangs missed, as long as one message takes', async () => {
    const { host, calls, release } = recordingHost();
    host.isSlow = true;
    const outbox = new Outbox(host);
    outbox.input(moved(1, 0, 0, 0));
    await flush();
    for (let time = 1; time <= 5000; time++) outbox.input(moved(1, time, 0, time));
    host.isSlow = false;
    release();
    await flush();
    const [motion] = calls[1] as PointerMotion[];
    expect(motion?.time).toBe(5000);
    const times = [0, ...(motion?.trail ?? []).map((point) => point.time), 5000];
    expect(times.length - 2).toBeGreaterThan(32);
    expect(times.length - 2).toBeLessThanOrEqual(LIMITS.pointerTrail);
    const gaps = times.slice(1).map((time, index) => time - (times[index] ?? 0));
    expect(Math.max(...gaps)).toBeLessThanOrEqual(2 * Math.min(...gaps.slice(1, -1)) + 1);
  });

  it('never sends more points than one message takes, on a clock too coarse for the mouse', async () => {
    for (const newest of [4998, 4999, 5000]) {
      const { host, calls, release } = recordingHost();
      host.isSlow = true;
      const outbox = new Outbox(host);
      outbox.input(moved(1, 0, 0, 0));
      await flush();
      for (let time = 1; time <= newest; time++) {
        for (let repeat = 0; repeat < 3; repeat++) outbox.input(moved(1, time, repeat, time));
      }
      host.isSlow = false;
      release();
      await flush();
      const [motion] = calls[1] as PointerMotion[];
      expect(motion?.trail?.length).toBeGreaterThan(32);
      expect(motion?.trail?.length).toBeLessThanOrEqual(LIMITS.pointerTrail);
    }
  });

  it('never folds motion across a button press', async () => {
    const { host, calls } = recordingHost();
    const outbox = new Outbox(host);
    outbox.input(moved(1, 1, 1, 0));
    outbox.input({ type: 'pointer_button', id: 1, button: 272, pressed: true });
    outbox.input(moved(1, 2, 2, 8));
    outbox.input(moved(2, 3, 3, 16));
    await flush();
    expect((calls[0] as InputMessage[]).map((event) => event.type)).toEqual([
      'pointer_motion',
      'pointer_button',
      'pointer_motion',
      'pointer_motion',
    ]);
  });

  it('keeps paste and window commands in order with the input around them', async () => {
    const { host, calls } = recordingHost();
    const outbox = new Outbox(host);
    outbox.input({ type: 'key', code: 29, pressed: false });
    outbox.paste(false);
    outbox.input({ type: 'key', code: 29, pressed: true });
    outbox.command('close');
    await flush();
    expect(calls).toEqual([
      [{ type: 'key', code: 29, pressed: false }],
      'paste',
      [{ type: 'key', code: 29, pressed: true }],
      'close',
    ]);
  });

  it('says which pastes are to be plain text', async () => {
    const { host } = recordingHost();
    const outbox = new Outbox(host);
    outbox.paste(false);
    outbox.paste(true);
    await flush();
    expect(host.paste.mock.calls).toEqual([[false], [true]]);
  });

  it('waits for a slow call and folds what came meanwhile', async () => {
    const { host, calls, release } = recordingHost();
    host.isSlow = true;
    const outbox = new Outbox(host);
    outbox.input(moved(1, 1, 1, 0));
    await flush();
    outbox.input(moved(1, 2, 2, 8));
    outbox.input(moved(1, 3, 3, 16));
    // One keystroke of a composition, reported twice.
    outbox.input({ type: 'preedit', text: 'ni', cursor_begin: 2, cursor_end: 2, time: 20 });
    outbox.input({ type: 'preedit', text: 'ni', cursor_begin: 1, cursor_end: 1, time: 20 });
    await flush();
    expect(calls).toHaveLength(1);
    host.isSlow = false;
    release();
    await flush();
    expect(calls[1]).toEqual([
      { ...moved(1, 3, 3, 16), trail: [{ x: 2, y: 2, time: 8 }] },
      { type: 'preedit', text: 'ni', cursor_begin: 1, cursor_end: 1, time: 20 },
    ]);
  });

  it('keeps every key and every step of a composition apart, each with its own time', async () => {
    const { host, calls, release } = recordingHost();
    host.isSlow = true;
    const outbox = new Outbox(host);
    outbox.input({ type: 'key', code: 30, pressed: true, time: 1000 });
    await flush();
    const meanwhile: InputMessage[] = [
      { type: 'key', code: 48, pressed: true, time: 1040 },
      { type: 'key', code: 30, pressed: false, time: 1052 },
      { type: 'preedit', text: 'n', cursor_begin: 1, cursor_end: 1, time: 1200 },
      { type: 'preedit', text: 'ni', cursor_begin: 2, cursor_end: 2, time: 1290 },
      { type: 'commit', text: '你', time: 1400 },
      { type: 'preedit', text: '', cursor_begin: 0, cursor_end: 0, time: 1400 },
    ];
    for (const event of meanwhile) outbox.input({ ...event });
    host.isSlow = false;
    release();
    await flush();
    expect(calls).toEqual([[{ type: 'key', code: 30, pressed: true, time: 1000 }], meanwhile]);
  });

  it('sends at most 256 events in one call', async () => {
    const { host, calls } = recordingHost();
    const outbox = new Outbox(host);
    for (let index = 0; index < 300; index++) {
      outbox.input({ type: 'key', code: 30, pressed: index % 2 === 0 });
    }
    await flush();
    await flush();
    expect(calls.map((call) => call.length)).toEqual([256, 44]);
  });

  it('goes on after the shell refuses a call', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const { host, calls } = recordingHost();
    vi.mocked(host.input).mockRejectedValueOnce(new Error('gone'));
    const outbox = new Outbox(host);
    outbox.input({ type: 'key', code: 1, pressed: true });
    await flush();
    outbox.input({ type: 'key', code: 1, pressed: false });
    await flush();
    expect(calls).toEqual([[{ type: 'key', code: 1, pressed: false }]]);
    expect(warn).toHaveBeenCalledTimes(1);
  });
});
