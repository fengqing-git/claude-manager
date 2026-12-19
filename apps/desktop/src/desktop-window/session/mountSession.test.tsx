import { act, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { LinkedMessage, SessionMessage } from '../protocol';
import { mountSession } from './mountSession';

const ACTIVE: SessionMessage = {
  type: 'session',
  grant: {
    id: 'g1',
    name: '並肩工作',
    peerLabel: 'Mia Chen',
    connected: true,
    requestedAt: new Date(Date.now() - 80_000).toISOString(),
    startedAt: new Date(Date.now() - 61_000).toISOString(),
  },
  language: 'zh-TW',
  platform: 'windows',
};

beforeEach(() => void vi.useFakeTimers({ shouldAdvanceTime: true }));

afterEach(() => {
  vi.useRealTimers();
  document.body.replaceChildren();
  delete document.documentElement.dataset.platform;
});

async function show(end: (grant: string) => Promise<void>) {
  const strip = document.createElement('div');
  document.body.append(strip);
  const bar = mountSession(strip, end);
  await act(async () => bar.show(ACTIVE));
  return {
    strip,
    region: screen.getByRole('region', { name: '為你提供遠端服務的人' }),
    over: () => act(async () => bar.show({ ...ACTIVE, grant: null })),
    pass: (milliseconds: number) => act(() => vi.advanceTimersByTimeAsync(milliseconds)),
    user: userEvent.setup(),
  };
}

it('says in the strip who operates this computer, moves the window and ends the session', async () => {
  const end = vi.fn<(grant: string) => Promise<void>>().mockResolvedValue();
  const { strip, region, over, pass, user } = await show(end);
  expect(region).toHaveTextContent('正在接受「Mia Chen」的遠端服務並肩工作（官方）');
  expect(region).toHaveAttribute('data-look', 'strip');
  expect(region).toHaveAttribute('data-tauri-drag-region');
  expect(document.documentElement).toHaveAttribute('data-platform', 'windows');

  await user.click(within(region).getByRole('button', { name: '斷開' }));
  expect(within(region).getByRole('button')).toHaveTextContent('正在斷開…');
  await pass(10_000);
  expect(end.mock.calls).toEqual([['g1']]);

  await over();
  expect(strip).toBeEmptyDOMElement();
});

it('says in the strip whose computer a linked window shows, as plain text', async () => {
  const strip = document.createElement('div');
  document.body.append(strip);
  const bar = mountSession(strip, async () => {});
  const linked = (label: string): LinkedMessage => ({
    type: 'linked',
    label,
    language: 'zh-TW',
    platform: 'macos',
  });
  await act(async () => bar.show(linked('Ada')));
  const region = screen.getByRole('region', { name: '這是「Ada」的電腦' });
  expect(region).toHaveTextContent(/^「Ada」的電腦$/);
  expect(region).toHaveAttribute('title', '這是「Ada」的電腦');
  expect(region).toHaveAttribute('data-tauri-drag-region');
  expect(within(region).queryByRole('button')).toBeNull();

  const label = '<b>Ada</b> {label} $t(common.close)';
  await act(async () => bar.show(linked(label)));
  const name = within(region).getByText(label);
  expect(name.tagName).toBe('BDI');
  expect(name.childElementCount).toBe(0);
  expect(region).toHaveAttribute('title', `這是「${label}」的電腦`);
});

it('goes on sending 「斷開」 by itself until it gets through', async () => {
  const end = vi.fn<(grant: string) => Promise<void>>();
  // The shell is connecting to the background service again, and says so at once.
  end.mockRejectedValueOnce(new Error('disconnected'));
  end.mockRejectedValueOnce(new Error('disconnected'));
  end.mockResolvedValue();
  const { region, pass, user } = await show(end);
  await user.click(within(region).getByRole('button', { name: '斷開' }));
  expect(end).toHaveBeenCalledTimes(1);
  expect(within(region).getByRole('button')).toHaveTextContent('正在斷開…');
  await pass(1_500);
  expect(end).toHaveBeenCalledTimes(2);
  expect(within(region).getByRole('button')).toHaveTextContent('正在斷開…');
  await pass(10_000);
  expect(end.mock.calls).toEqual([['g1'], ['g1'], ['g1']]);
});

it('stops sending it once the session is gone', async () => {
  const end = vi.fn<(grant: string) => Promise<void>>().mockRejectedValue(new Error('no'));
  const { region, over, pass, user } = await show(end);
  await user.click(within(region).getByRole('button', { name: '斷開' }));
  await over();
  await pass(10_000);
  expect(end).toHaveBeenCalledTimes(1);
});
