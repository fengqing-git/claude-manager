import { describe, expect, it, vi } from 'vitest';
import { type InputHost, Outbox } from './outbox';
import type { InputMessage } from './protocol';

function recordingHost() {
  const calls: (InputMessage[] | string)[] = [];
  let release: (() => void) | null = null;
  const host = {
    isSlow: false as boolean,
    input: vi.fn(async (events: InputMessage[]) => {
      calls.push(structuredClone(events));
      if (host.isSlow) await new Promise<void>((resolve) => (release = resolve));
    }),
    paste: vi.fn(async () => {
      calls.push('paste');
    }),
    windowCommand: vi.fn(async (command: string) => {
      calls.push(command);
    }),
  } satisfies InputHost & { isSlow: boolean };
  return { host, calls, release: () => release?.() };
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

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

  it('keeps only the latest pointer position and adds up scrolling', async () => {
    const { host, calls } = recordingHost();
    const outbox = new Outbox(host);
    outbox.input({ type: 'pointer_motion', id: 1, x: 1, y: 1 });
    outbox.input({ type: 'pointer_motion', id: 1, x: 5, y: 6 });
    outbox.input({ type: 'scroll', id: 1, dx: 0, dy: 3, discrete: false });
    outbox.input({ type: 'scroll', id: 1, dx: 1, dy: 4, discrete: false });
    outbox.input({ type: 'scroll', id: 1, dx: 0, dy: 100, discrete: true });
    await flush();
    expect(calls).toEqual([
      [
        { type: 'pointer_motion', id: 1, x: 5, y: 6 },
        { type: 'scroll', id: 1, dx: 1, dy: 7, discrete: false },
        { type: 'scroll', id: 1, dx: 0, dy: 100, discrete: true },
      ],
    ]);
  });

  it('never folds motion across a button press', async () => {
    const { host, calls } = recordingHost();
    const outbox = new Outbox(host);
    outbox.input({ type: 'pointer_motion', id: 1, x: 1, y: 1 });
    outbox.input({ type: 'pointer_button', id: 1, button: 272, pressed: true });
    outbox.input({ type: 'pointer_motion', id: 1, x: 2, y: 2 });
    outbox.input({ type: 'pointer_motion', id: 2, x: 3, y: 3 });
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
    outbox.paste();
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

  it('waits for a slow call and folds what came meanwhile', async () => {
    const { host, calls, release } = recordingHost();
    host.isSlow = true;
    const outbox = new Outbox(host);
    outbox.input({ type: 'pointer_motion', id: 1, x: 1, y: 1 });
    await flush();
    outbox.input({ type: 'pointer_motion', id: 1, x: 2, y: 2 });
    outbox.input({ type: 'pointer_motion', id: 1, x: 3, y: 3 });
    outbox.input({ type: 'preedit', text: 'n', cursor_begin: 1, cursor_end: 1 });
    outbox.input({ type: 'preedit', text: 'ni', cursor_begin: 2, cursor_end: 2 });
    await flush();
    expect(calls).toHaveLength(1);
    host.isSlow = false;
    release();
    await flush();
    expect(calls[1]).toEqual([
      { type: 'pointer_motion', id: 1, x: 3, y: 3 },
      { type: 'preedit', text: 'ni', cursor_begin: 2, cursor_end: 2 },
    ]);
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
