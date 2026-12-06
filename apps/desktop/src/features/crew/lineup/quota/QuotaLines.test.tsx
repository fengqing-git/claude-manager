import { screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CrewWorker, TeamQuotaReading } from '@/ipc/types';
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
});
