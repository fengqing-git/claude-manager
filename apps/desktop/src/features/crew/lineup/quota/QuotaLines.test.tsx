import { screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CrewWorker, HostAgent, TeamQuotaReading } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { QuotaLines } from './QuotaLines';

const NOW = Date.parse('2026-11-30T10:00:00Z');
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const at = (ms: number) => new Date(NOW + ms).toISOString();

const weekly = (name: string, usedPercent: number, readAgo: number): TeamQuotaReading => ({
  window: 'weekly',
  minutes: 10_080,
  name,
  source: 'agent_command',
  usedPercent,
  resetsAt: at(3 * DAY),
  observedAt: at(-readAgo),
});

/** An agent with one model group read moments ago and another its source stopped reading. */
const worker: CrewWorker = {
  worker: { agent: 'a6ag' },
  name: 'Antigravity',
  kind: 'antigravity',
  state: 'ready',
  windows: [weekly('Gemini', 45, 3 * MINUTE), weekly('Claude', 97, 20 * HOUR)],
  running: [],
  isLive: true,
};

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(NOW);
});

afterEach(() => {
  vi.useRealTimers();
});

describe('a member’s usage lines', () => {
  it('greys a stale line and says when it was read in place of its reset, line by line', async () => {
    const view = renderWithProviders(<QuotaLines worker={worker} />);
    const fresh = await screen.findByRole('meter', { name: 'Gemini 每週' });
    const stale = screen.getByRole('meter', { name: 'Claude 每週' });
    expect(fresh).not.toHaveAttribute('data-stale');
    expect(fresh).toHaveTextContent(/45%.+恢復$/);
    expect(stale).toHaveAttribute('data-stale');
    expect(stale).toHaveAttribute('data-tone', 'warn');
    expect(stale).toHaveTextContent(/97%20 小時前讀取$/);
    view.unmount();
  });

  it('is one line where it is paid by use', async () => {
    const { windows: _windows, ...rest } = worker;
    const paid = { ...rest, isPaidByUse: true };
    const view = renderWithProviders(<QuotaLines worker={paid} />);
    expect(await screen.findByText('用的是 API，沒有方案額度')).toBeVisible();
    expect(screen.queryByRole('meter')).toBeNull();
    expect(screen.queryByRole('button')).toBeNull();
    view.unmount();
  });

  it('says under a line about when it runs out at this rate, and so does its meter', async () => {
    const five: TeamQuotaReading = {
      window: 'five_hour',
      minutes: 300,
      name: 'Gemini',
      source: 'agent_command',
      usedPercent: 70,
      resetsAt: at(2 * HOUR),
      observedAt: at(-3 * MINUTE),
      runsOutAt: at(40 * MINUTE),
    };
    const view = renderWithProviders(
      <QuotaLines worker={{ ...worker, windows: [five, weekly('Gemini', 45, 3 * MINUTE)] }} />,
    );
    const meter = await screen.findByRole('meter', { name: 'Gemini 5 小時' });
    expect(meter).toHaveAttribute(
      'aria-valuetext',
      'Gemini 5 小時額度已用 70%，照目前速度約 40 分鐘後用完（恢復前），2 小時後恢復，3 分鐘前讀取',
    );
    expect(within(meter).getByText('照目前速度約 40 分鐘後用完（恢復前）')).toHaveAttribute(
      'data-soon',
    );
    expect(screen.getByRole('meter', { name: 'Gemini 每週' })).not.toHaveTextContent('用完');
    view.unmount();
  });

  it('tells a screen reader when every line was read, as old once it is stale', async () => {
    const view = renderWithProviders(<QuotaLines worker={worker} />);
    expect(await screen.findByRole('meter', { name: 'Gemini 每週' })).toHaveAttribute(
      'aria-valuetext',
      expect.stringMatching(/^Gemini 每週額度已用 45%，.+恢復，3 分鐘前讀取$/),
    );
    expect(screen.getByRole('meter', { name: 'Claude 每週' })).toHaveAttribute(
      'aria-valuetext',
      expect.stringMatching(/^Claude 每週額度已用 97%，快用完了，.+恢復，這是 20 小時前的讀數$/),
    );
    view.unmount();
  });

  it('shows nothing for a Gemini CLI, as for an agent whose usage is never read', async () => {
    const agent = (kind: HostAgent['kind'], cli?: string): HostAgent => ({
      id: 'a5gm',
      name: 'Gemini',
      kind,
      ...(cli ? { cli: { id: cli, name: cli } } : {}),
      program: '/opt/homebrew/bin/gemini',
      args: [],
      concurrency: 1,
    });
    const unread: CrewWorker = { ...worker, kind: 'gemini', windows: [] };
    const show = async (of: HostAgent) => {
      const view = renderWithProviders(
        <section aria-label="card">
          <QuotaLines worker={unread} agent={of} />
        </section>,
      );
      return { view, card: await screen.findByRole('region', { name: 'card' }) };
    };
    const kimi = await show(agent('cli', 'kimi'));
    expect(kimi.card).toHaveTextContent('還沒有額度讀數');
    kimi.view.unmount();
    for (const of of [agent('gemini'), agent('custom'), agent('cli', 'opencode')]) {
      const { view, card } = await show(of);
      expect(card).toBeEmptyDOMElement();
      view.unmount();
    }
  });
});
