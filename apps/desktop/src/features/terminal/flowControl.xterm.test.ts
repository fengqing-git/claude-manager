import { Terminal } from '@xterm/xterm';
import { describe, expect, it } from 'vitest';
import { FlowControl } from './flowControl';

const TEXT = 'a…b。「這」';

/** Writes `chunks` through flow control into a real terminal and returns its first line. */
async function firstLineAfter(chunks: Uint8Array[]): Promise<string> {
  const terminal = new Terminal({ cols: 40, rows: 2, allowProposedApi: true });
  let parsed = 0;
  const total = chunks.reduce((sum, chunk) => sum + chunk.byteLength, 0);
  await new Promise<void>((resolve) => {
    const flow = new FlowControl(
      (data, done) => terminal.write(data, done),
      (bytes) => {
        parsed += bytes;
        if (parsed === total) resolve();
      },
    );
    for (const chunk of chunks) flow.push(chunk);
  });
  const line = terminal.buffer.active.getLine(0)?.translateToString(true) ?? '';
  terminal.dispose();
  return line;
}

describe('FlowControl with xterm', () => {
  it('shows every character however the output was cut', async () => {
    const bytes = new TextEncoder().encode(TEXT);
    for (let cut = 1; cut < bytes.byteLength; cut += 1) {
      const line = await firstLineAfter([bytes.subarray(0, cut), bytes.subarray(cut)]);
      expect(line, `cut after byte ${cut}`).toBe(TEXT);
    }
  });
});
