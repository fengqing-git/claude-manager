import { screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CrewGoal } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { LeadDelay } from './LeadDelay';

const NOW = new Date(2026, 11, 23, 14, 30);
const goesOnAt = new Date(2026, 11, 23, 14, 35).toISOString();

/** The line of a goal that stands so, if it says anything. */
async function line(goal: Partial<CrewGoal>) {
  renderWithProviders(
    <>
      <LeadDelay goal={goal as CrewGoal} />
      <p>its box</p>
    </>,
  );
  await screen.findByText('its box');
  return screen.queryByRole('status');
}

describe('the line under the pilot’s box', () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW, toFake: ['Date'] });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('says when the pilot goes on by itself after a turn that failed', async () => {
    expect(await line({ goesOnAt })).toHaveTextContent('剛才出了點問題，14:35 會自己接著做');
  });

  it('says first what an answer waits for just now', async () => {
    const delay = { reason: 'compacting' as const, since: NOW.toISOString() };
    expect(await line({ goesOnAt, delay })).toHaveTextContent('正在壓縮對話，壓縮完就回你…');
  });

  it('says that news waits for the person’s word', async () => {
    expect(await line({ newsWaits: true })).toHaveTextContent('有新消息，等你說一聲');
  });

  it('leaves it to the line over the box that the pilot’s program comes back', async () => {
    const delay = { reason: 'claude' as const, since: NOW.toISOString() };
    expect(await line({ state: 'running', goesOnAt, newsWaits: true, delay })).toBeNull();
  });

  it('says that the pilot starts', async () => {
    const delay = { reason: 'claude' as const, since: NOW.toISOString() };
    expect(await line({ state: 'starting', delay })).toHaveTextContent('Claude Code 正在啟動…');
  });

  it('is not there when nothing is to come by itself', async () => {
    expect(await line({})).toBeNull();
  });
});
