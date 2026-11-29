import { screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { refreshContext, refreshMcp, refreshUsage } from './bridgeSession';
import { useChatStore } from './chatStore';
import { UsageMeter } from './UsageMeter';

vi.mock('./bridgeSession', () => ({
  refreshUsage: vi.fn(),
  refreshContext: vi.fn(),
  refreshMcp: vi.fn(),
  reconnectMcp: vi.fn(),
  showChatPane: vi.fn(),
}));

const TAB = 'tab';

function say(event: Record<string, unknown>) {
  useChatStore.getState().receive(TAB, { type: 'event', event } as never);
}

const USAGE = {
  kind: 'usage',
  usage: {
    contextTokens: 33_100,
    contextWindow: 1_000_000,
    contextPercent: 3,
    costUsd: 0,
    rateLimits: [{ kind: 'seven_day', percentUsed: 62, resetsAt: null }],
  },
};

const CONTEXT = {
  kind: 'context',
  model: 'claude-opus-5-5',
  total: 39_300,
  max: 1_000_000,
  percent: 4,
  categories: [
    { name: 'System prompt', tokens: 2_600, kind: 'used' },
    { name: 'System tools', tokens: 34_100, kind: 'used' },
    { name: 'Custom agents', tokens: 0, kind: 'used' },
    { name: 'Something new', tokens: 44, kind: 'used' },
    { name: 'Deferred tools', tokens: 900, kind: 'deferred' },
    { name: 'Free space', tokens: 927_700, kind: 'free' },
    { name: 'Autocompact buffer', tokens: 33_000, kind: 'buffer' },
  ],
};

function meter(isOpen: boolean) {
  return renderWithProviders(<UsageMeter tabId={TAB} isOpen={isOpen} onOpenChange={vi.fn()} />);
}

describe('usage panel', () => {
  beforeEach(() => {
    vi.mocked(refreshUsage).mockClear();
    vi.mocked(refreshContext).mockClear();
    useChatStore.getState().begin(TAB);
    useChatStore.getState().activate(TAB, '2.1.325', 'claude-opus-5-5', 'high');
  });

  it('asks for fresh numbers each time it opens', async () => {
    meter(true);
    await screen.findByRole('dialog');
    expect(refreshUsage).toHaveBeenCalledWith(TAB);
    expect(refreshContext).toHaveBeenCalledWith(TAB);
    expect(refreshMcp).toHaveBeenCalledWith(TAB);
  });

  it('asks for nothing while closed', async () => {
    meter(false);
    await screen.findByRole('button');
    expect(refreshUsage).not.toHaveBeenCalled();
  });

  it('shows the limits and what fills the context in one place', async () => {
    say(USAGE);
    say(CONTEXT);
    meter(true);
    const panel = await screen.findByRole('dialog');
    expect(within(panel).getByText('每週')).toBeInTheDocument();
    expect(within(panel).getByText('已使用 62%')).toBeInTheDocument();
    expect(within(panel).getByText('39.3k / 1M tokens')).toBeInTheDocument();
    expect(within(panel).getByText('已使用 4%')).toBeInTheDocument();
    expect(within(panel).getByText('自動壓縮保留 33k')).toBeInTheDocument();
    const legend = within(within(panel).getByRole('list')).getAllByRole('listitem');
    expect(legend.map((row) => row.textContent)).toEqual([
      '系統提示2.6k',
      '內建工具34.1k',
      'Something new44',
    ]);
    // The parts are only drawn: the one control is the MCP list's.
    expect(
      within(panel)
        .getAllByRole('button')
        .map((button) => button.textContent),
    ).toEqual([expect.stringContaining('MCP 伺服器')]);
  });

  it('names every part for a screen reader', async () => {
    say(CONTEXT);
    meter(true);
    await screen.findByRole('dialog');
    expect(
      screen.getByRole('img', { name: /系統提示 2\.6k、內建工具 34\.1k/ }),
    ).toBeInTheDocument();
  });

  it('falls back to the last response’s count until the breakdown comes', async () => {
    say(USAGE);
    meter(true);
    const panel = await screen.findByRole('dialog');
    expect(within(panel).getByText('33.1k / 1M tokens')).toBeInTheDocument();
    expect(within(panel).queryByRole('list')).toBeNull();
  });

  it('says it is waiting when it knows nothing yet', async () => {
    meter(true);
    const panel = await screen.findByRole('dialog');
    expect(within(panel).getByText('正在取得用量…')).toBeInTheDocument();
  });

  it('forgets the breakdown when a new turn changes it', async () => {
    say(CONTEXT);
    say({ kind: 'turn_start', turn: 't' });
    expect(useChatStore.getState().chats[TAB]?.context).toBeNull();
  });
});
