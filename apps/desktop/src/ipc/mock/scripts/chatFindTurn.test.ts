import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { parseToolDetail } from '@/features/claudeChat/toolDetail';
import { foldDiff, patchFileDiff } from '@/features/claudeChat/tools/diffModel';
import { PREVIEW_LINES } from '@/features/claudeChat/tools/OutputBlock';
import { createMockConnection, type MockConnection } from '../index';
import { NEEDLE } from './chatFindTurn';
import { openChat, parsed } from './chatHarness';

let connection: MockConnection;

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

type Said = { kind: string; text?: string; tool?: string; id?: string; detail?: unknown };

async function findTurn(prompt: string): Promise<Said[]> {
  const chat = await openChat(connection);
  chat.send({ type: 'submit', text: prompt });
  const messages = (await chat.take(2000)) as { event?: Said }[];
  for (const message of messages) expect(parsed(message)).not.toBeNull();
  return messages.flatMap((message) => (message.event ? [message.event] : []));
}

const hasNeedle = (value: unknown) => JSON.stringify(value ?? '').includes(NEEDLE);

describe('the mock’s turn to find in', () => {
  it('hides the needle only where the view folds things away', async () => {
    const events = await findTurn('尋找');
    expect(events.at(-1)).toMatchObject({ kind: 'turn_end', reason: 'answer' });
    const holding = events.filter(hasNeedle).map((said) => `${said.kind} ${said.id ?? ''}`.trim());
    expect(holding).toEqual([
      'thinking',
      'tool_end tool-find-test-1',
      'tool_start tool-find-edit-1',
      'tool_end tool-find-edit-1',
    ]);
    expect(events.filter((said) => said.kind === 'text').some(hasNeedle)).toBe(false);

    // Deep in a 60-line output, far below the lines a row shows at first.
    const output = events.find(
      (said) => said.id === 'tool-find-test-1' && said.kind === 'tool_end',
    );
    const lines = (output?.text ?? '').split('\n');
    expect(lines).toHaveLength(60);
    expect(lines.findIndex((line) => line.includes(NEEDLE))).toBeGreaterThan(PREVIEW_LINES);

    // In the middle of a diff the view folds.
    const edit = events.find((said) => said.id === 'tool-find-edit-1' && said.kind === 'tool_end');
    const detail = parseToolDetail(edit?.detail);
    if (detail?.kind !== 'patch') throw new Error('the edit has no patch');
    const diff = patchFileDiff(detail);
    const folded = diff && foldDiff(diff.entries);
    expect(folded).not.toBeNull();
    expect([...(folded?.head ?? []), ...(folded?.tail ?? [])].some(hasNeedle)).toBe(false);
    expect(diff?.entries.some(hasNeedle)).toBe(true);
  });

  it('is asked for in English as well, as a word of its own', async () => {
    expect((await findTurn('please find it')).some(hasNeedle)).toBe(true);
    expect((await findTurn('my findings')).some(hasNeedle)).toBe(false);
  });
});
