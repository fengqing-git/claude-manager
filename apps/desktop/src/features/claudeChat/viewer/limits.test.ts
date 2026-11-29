import { describe, expect, it } from 'vitest';
import * as limits from './limits';
import { cutUtf8 } from './limits';

/** A file of the Rust crates, which lie outside what Vite serves; tests run in `apps/desktop`. */
async function rust(path: string): Promise<string> {
  const fs = (await import(/* @vite-ignore */ `node:${'fs'}`)) as {
    readFileSync(path: string, encoding: 'utf8'): string;
  };
  const { process } = globalThis as unknown as { process: { cwd(): string } };
  return fs.readFileSync(`${process.cwd()}/../../crates/${path}`, 'utf8');
}

/** `pub const NAME: usize = 64 * 1024;` and the like, as numbers. */
function constantsOf(source: string): Record<string, number> {
  const found: Record<string, number> = {};
  for (const [, name, value] of source.matchAll(/(?:pub )?const (\w+): \w+ = ([\d_\s*]+);/g)) {
    if (!name || !value) continue;
    found[name] = value
      .split('*')
      .map((factor) => Number(factor.trim().replaceAll('_', '')))
      .reduce((product, factor) => product * factor, 1);
  }
  return found;
}

describe('the contract’s bounds', () => {
  it('are the ones `cm-chat-proto` and the engine keep', async () => {
    const kept = {
      ...constantsOf(await rust('cm-chat-proto/src/limits.rs')),
      ...constantsOf(await rust('cm-chat/src/conversation/items.rs')),
    };
    const mirrored = Object.entries(limits).filter(([, value]) => typeof value === 'number');
    expect(mirrored.length).toBeGreaterThan(8);
    for (const [name, value] of mirrored) {
      // The engine keeps a command's output to four of a tool's (`events.rs`).
      if (name === 'MAX_COMMAND_BYTES') continue;
      expect(kept[name], name).toBe(value);
    }
  });

  it('cut texts on whole characters', () => {
    expect(cutUtf8('你好', 4)).toBe('你');
    expect(cutUtf8('你好', 6)).toBe('你好');
    expect(cutUtf8('a😀', 4)).toBe('a');
    expect(cutUtf8('abc', 0)).toBe('');
    expect(cutUtf8('x'.repeat(10), 100)).toBe('x'.repeat(10));
  });
});
