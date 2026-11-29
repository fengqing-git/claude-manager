import type { Channel } from '@tauri-apps/api/core';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { AttachParams, StreamEvent } from '../types';
import { createTauriDaemon } from './daemon';
import { attachChatHost, attachTerminal, startHeldTerminal } from './terminal';

interface TauriInternals {
  runCallback(id: number, data: unknown): void;
}

/** Delivers a message the way the shell does: through the Channel's callback, in order. */
function send(channel: Channel<unknown>, index: number, message: unknown): void {
  (window as unknown as { __TAURI_INTERNALS__: TauriInternals }).__TAURI_INTERNALS__.runCallback(
    channel.id,
    { index, message },
  );
}

/** Lets pending promise callbacks run. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

const bridge: AttachParams = {
  instance: 'claude1',
  program: { shell: { argv: ['python3', '-I', '-c', 'loader'] } },
  cwd: '/Users/me/Developer/app',
  tty: null,
  env: { colorterm: null, termProgram: null, termProgramVersion: null },
  origin: 'Claude Manager',
  clipboard: false,
};

/** Records the shell commands, answering `terminal_open` with `handle`. */
function recordCommands(handle: Promise<number> | number = 5) {
  const commands: { command: string; payload: Record<string, unknown> }[] = [];
  mockIPC((command, payload) => {
    commands.push({ command, payload: payload as Record<string, unknown> });
    if (command === 'terminal_open') return handle;
    if (command === 'connection_state') return { state: 'connecting' };
    return null;
  });
  return commands;
}

afterEach(() => clearMocks());

describe('a held session through the shell', () => {
  it('starts with its host next to the usual parameters', async () => {
    const commands = recordCommands();
    const session = startHeldTerminal(
      bridge,
      { id: 'h1', role: 'bridge' },
      { onEvent: vi.fn(), onData: vi.fn() },
    );
    await settle();
    const [open] = commands;
    expect(open?.command).toBe('terminal_open');
    expect(open?.payload.request).toEqual({ ...bridge, host: { id: 'h1', role: 'bridge' } });
    expect(open?.payload.chatHost).toBeUndefined();
    await expect(session.pasteImage(new Uint8Array([1]))).rejects.toMatchObject({
      code: 'invalid_request',
    });
  });

  it('attaches again and hands on the replay, its size changes and the live output', async () => {
    const commands = recordCommands(8);
    const onEvent = vi.fn<(event: StreamEvent) => void>();
    const onData = vi.fn();
    attachChatHost({ host: 'h1', role: 'terminal', after: 42 }, { onEvent, onData });
    await settle();
    const [open] = commands;
    expect(open?.payload.chatHost).toEqual({ host: 'h1', role: 'terminal', after: 42 });
    expect(open?.payload.request).toBeUndefined();
    const channel = open?.payload.channel as Channel<unknown>;
    send(channel, 0, { replay: { from: 42, next: 50, snapshot: 0 } });
    send(channel, 1, { resize: { cols: 100, rows: 30 } });
    send(channel, 2, new Uint8Array([1, 2]).buffer);
    send(channel, 3, { live: { next: 50 } });
    send(channel, 4, { detached: { reason: 'taken_over' } });
    expect(onEvent.mock.calls.map(([event]) => event)).toEqual([
      { replay: { from: 42, next: 50, snapshot: 0 } },
      { resize: { cols: 100, rows: 30 } },
      { live: { next: 50 } },
      { detached: { reason: 'taken_over' } },
    ]);
    expect(onData).toHaveBeenCalledWith(new Uint8Array([1, 2]));
  });

  it('detaches instead of closing, even before the shell named it', async () => {
    let open!: (handle: number) => void;
    const commands = recordCommands(new Promise<number>((resolve) => (open = resolve)));
    const session = attachChatHost(
      { host: 'h1', role: 'bridge' },
      { onEvent: vi.fn(), onData: vi.fn() },
    );
    session.detach();
    session.close();
    open(11);
    await settle();
    const leaving = commands.filter(({ command }) => command === 'terminal_close');
    expect(leaving.map(({ payload }) => payload)).toEqual([{ handle: 11, detach: true }]);
  });

  it('still ends the program when the window closes it', async () => {
    const commands = recordCommands(12);
    const session = startHeldTerminal(
      bridge,
      { id: 'h1', role: 'terminal' },
      { onEvent: vi.fn(), onData: vi.fn() },
    );
    await settle();
    session.close();
    session.detach();
    await settle();
    const leaving = commands.filter(({ command }) => command === 'terminal_close');
    expect(leaving.map(({ payload }) => payload)).toEqual([{ handle: 12 }]);
  });

  it('leaves a plain terminal’s commands as they were', async () => {
    const commands = recordCommands(3);
    const session = attachTerminal(bridge, { onEvent: vi.fn(), onData: vi.fn() });
    await settle();
    session.close();
    await settle();
    expect(commands.at(0)?.payload.request).toEqual(bridge);
    expect(commands.at(-1)).toEqual({ command: 'terminal_close', payload: { handle: 3 } });
  });

  it('is part of the shell’s daemon client', () => {
    recordCommands();
    const client = createTauriDaemon();
    expect(client.startHeldTerminal).toBe(startHeldTerminal);
    expect(client.attachChatHost).toBe(attachChatHost);
  });
});
