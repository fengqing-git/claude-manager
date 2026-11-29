import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { ids } from './fixtures';
import { createMockConnection, type MockConnection } from './index';
import { CWD } from './scripts/chatHarness';

let connection: MockConnection;

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

/** An `init` line of about `size` characters, as large plugin files make it. */
const initOf = (size: number) =>
  `${JSON.stringify({ type: 'init', token: 't', session: 's', files: { 'pad.txt': 'x'.repeat(size) } })}\n`;

/** Opens a chat bridge; `write` runs at once, or when the session says it is ready. */
function openBridge(write: (input: (text: string) => void) => void, when: 'now' | 'ready') {
  const types: string[] = [];
  const decoder = new TextDecoder();
  let input: (text: string) => void = () => {};
  const session = connection.client.attachTerminal(
    {
      instance: ids.work,
      program: { shell: { argv: ['python3', '-I', '-c', ''] } },
      cwd: CWD,
      tty: null,
      env: { colorterm: null, termProgram: null, termProgramVersion: null },
      origin: 'Claude Manager',
      clipboard: false,
    },
    {
      onEvent: (streamEvent) => {
        if (when === 'ready' && 'ready' in streamEvent) write(input);
      },
      onData: (data) => {
        for (const line of decoder.decode(data).split('\n')) {
          if (line) types.push((JSON.parse(line) as { type: string }).type);
        }
      },
    },
  );
  input = (text) => session.write(text);
  if (when === 'now') write(input);
  return types;
}

it('keeps what is written before the session runs up to 64 KiB, as the daemon does', async () => {
  const small = openBridge((input) => input(initOf(60_000)), 'now');
  const large = openBridge((input) => input(initOf(70_000)), 'now');
  await vi.advanceTimersByTimeAsync(1000);
  expect(small).toContain('ready');
  // The daemon drops a write that would go past its limit; the line never arrives whole.
  expect(large).toEqual([]);
});

it('hands over everything written once the session said it is ready', async () => {
  const large = openBridge((input) => input(initOf(70_000)), 'ready');
  await vi.advanceTimersByTimeAsync(1000);
  expect(large).toContain('ready');
});
