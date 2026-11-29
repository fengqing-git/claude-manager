import { screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { groupRows, TranscriptFrame } from '../ChatTranscript';
import { type ChatItem, INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import type { ChatUsage } from '../protocol';

const TAB = 'tab';
const SUBSCRIPTION: ChatUsage = {
  contextTokens: null,
  contextWindow: null,
  contextPercent: null,
  rateLimits: [{ kind: 'five_hour', percentUsed: 10, resetsAt: null }],
  costUsd: null,
};
const BY_USAGE: ChatUsage = { ...SUBSCRIPTION, rateLimits: [] };

const prompt = (id: string): ChatItem => ({ kind: 'user', id, text: id, images: [] });
const reply = (id: string, text = id): ChatItem => ({ kind: 'assistant', id, text });
const edit = (id: string, path: string): ChatItem => ({
  kind: 'tool',
  id,
  tool: 'Edit',
  input: { file_path: path, old_string: 'a', new_string: 'b' },
  state: 'done',
  output: '',
});
const summary = (over: Partial<Extract<ChatItem, { kind: 'turn_summary' }>> = {}): ChatItem => ({
  kind: 'turn_summary',
  id: 's1',
  files: 2,
  durationMs: 72_000,
  tokens: { input: 1200, output: 8400, cacheRead: 51_000, cacheWrite: 3100 },
  costUsd: 0.42,
  ...over,
});

function seed(usage: ChatUsage | null) {
  useChatStore.setState({
    chats: { [TAB]: { ...INITIAL_CHAT, phase: 'active', pane: 'chat', usage } },
  });
}

async function line(items: readonly ChatItem[], isLive = true) {
  renderWithProviders(
    <TranscriptFrame
      tabId={TAB}
      rows={groupRows(items)}
      isRunning={false}
      isLive={isLive}
      onShowTerminal={() => {}}
    />,
  );
  const log = await screen.findByRole('log');
  return log;
}

const summaries = (log: HTMLElement) =>
  [...log.querySelectorAll('.summary')].map((element) => element.textContent);

beforeEach(() => seed(SUBSCRIPTION));

describe('the line under a turn', () => {
  it('reads files, time and tokens in that order, and no cost on a subscription', async () => {
    const log = await line([prompt('p1'), reply('a'), summary()]);
    expect(summaries(log)).toEqual(['改了 2 個檔案 · 1m 12s · 8.4k tokens']);
  });

  it('adds what the turn cost when the session is billed by usage', async () => {
    seed(BY_USAGE);
    const log = await line([prompt('p1'), reply('a'), summary()]);
    expect(summaries(log)).toEqual(['改了 2 個檔案 · 1m 12s · 8.4k tokens · $0.42']);
    expect(within(log).getByText('$0.42')).toHaveAttribute(
      'title',
      '依公開定價估算，可能和帳單不同',
    );
  });

  it('says a cost too small to round is under a cent, and leaves out one of nothing', async () => {
    seed(BY_USAGE);
    const tiny = await line([prompt('p1'), reply('a'), summary({ costUsd: 0.004 })]);
    expect(summaries(tiny)).toEqual(['改了 2 個檔案 · 1m 12s · 8.4k tokens · 不到 $0.01']);
  });

  it('leaves out what it does not know, and files when none changed', async () => {
    const log = await line([
      prompt('p1'),
      reply('a'),
      summary({ files: 0, durationMs: null, tokens: null, costUsd: null }),
    ]);
    expect(summaries(log)).toEqual([]);
    // The actions still have their line.
    expect(within(log).getAllByRole('button', { name: '複製' })).toHaveLength(2);
  });

  it('explains the tokens when the plugin counted them, not when the status line did', async () => {
    const counted = await line([prompt('p1'), reply('a'), summary()]);
    expect(within(counted).getByText('8.4k tokens')).toHaveAttribute(
      'title',
      '輸入 1,200、輸出 8,400、快取讀取 51,000、快取寫入 3,100',
    );
  });

  it('has no explanation for a count the status line kept', async () => {
    const kept = await line([
      prompt('p1'),
      reply('a'),
      summary({ tokens: { input: 0, output: 900, cacheRead: 0, cacheWrite: 0 } }),
    ]);
    expect(within(kept).getByText('900 tokens')).not.toHaveAttribute('title');
  });

  it('counts a saved turn’s files from its calls, and says nothing else', async () => {
    const log = await line(
      [
        prompt('p1'),
        edit('e1', '/w/a.rs'),
        edit('e2', '/w/a.rs'),
        edit('e3', '/w/b.rs'),
        reply('a'),
      ],
      false,
    );
    expect(summaries(log)).toEqual(['改了 2 個檔案']);
  });

  it('puts the turn’s actions on the same line, after the words', async () => {
    const log = await line([prompt('p1'), reply('a', 'all done'), summary()]);
    const footer = log.querySelector('.footer');
    expect(footer).not.toBeNull();
    const copy = within(footer as HTMLElement).getByRole('button', { name: '複製' });
    const words = within(footer as HTMLElement).getByText(/改了 2 個檔案/);
    expect(words.compareDocumentPosition(copy) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('gives no second line to a task that ended after the turn', async () => {
    const log = await line([
      prompt('p1'),
      reply('a'),
      summary(),
      {
        kind: 'task_result',
        id: 'e1',
        taskId: 'bash_1',
        taskKind: 'shell',
        title: 'npm test',
        state: 'done',
        summary: '',
        durationMs: null,
      },
    ]);
    expect(log.querySelectorAll('.footer')).toHaveLength(1);
    expect(within(log).getByText(/npm test/)).toBeInTheDocument();
  });
});
