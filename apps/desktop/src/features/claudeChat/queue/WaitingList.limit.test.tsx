import { act, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n, LANGUAGES } from '@/i18n';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { QueuedPrompt } from '../chatModel';
import { patchChat, showChat } from '../chatTestKit';
import { WaitingList } from './WaitingList';

const announce = vi.hoisted(() => vi.fn());
vi.mock('@/ui/LiveRegion', () => ({ announce }));

const TAB = 'tab';
const NOW = new Date(2026, 11, 23, 9, 0).getTime();
const HOUR_MS = 3_600_000;

const entry = (id: string, state: QueuedPrompt['state'] = 'waiting'): QueuedPrompt => ({
  id,
  text: `message ${id}`,
  images: [],
  state,
});
const KEPT = [entry('a', 'failed'), entry('b')];
const UNSENT = '2 則訊息還沒送出，再送一則時會一起送出。不要的先收回或刪除。';

async function list() {
  const onSendNow = vi.fn();
  const rendered = renderWithProviders(
    <WaitingList
      tabId={TAB}
      onTakeBack={vi.fn()}
      onDiscard={vi.fn()}
      onSendNow={onSendNow}
      onEmptied={vi.fn()}
    />,
  );
  const region = await screen.findByRole('region', { name: '等待中的訊息' });
  return { ...rendered, onSendNow, region };
}

beforeEach(() => {
  announce.mockClear();
  vi.useFakeTimers({ now: NOW, shouldAdvanceTime: true });
  showChat(TAB);
});

afterEach(() => vi.useRealTimers());

describe('messages kept by a used-up limit', () => {
  it('say which one and until when, and that they do not go by themselves', async () => {
    patchChat(TAB, {
      waiting: KEPT,
      usageLimit: { window: 'five_hour', resetsAt: NOW + 2 * HOUR_MS },
    });
    const { region, user, onSendNow } = await list();
    expect(within(region).getByText('5 小時額度用完了，上午11:00 恢復')).toBeVisible();
    expect(within(region).getByText('2 則訊息先留著，不會自動送出')).toBeVisible();
    // Nothing went wrong with the message itself.
    expect(within(region).queryByText('沒有送出')).toBeNull();
    for (const row of within(region).getAllByRole('listitem')) {
      expect(row).toHaveAttribute('data-state', 'waiting');
    }
    await user.click(within(region).getByRole('button', { name: '立即送出' }));
    expect(onSendNow).toHaveBeenCalledTimes(1);
  });

  it('give the date of a reset on another day', async () => {
    const resetsAt = new Date(2026, 11, 26, 8, 51).getTime();
    patchChat(TAB, { waiting: KEPT, usageLimit: { window: 'seven_day', resetsAt } });
    const { region } = await list();
    expect(within(region).getByText('每週額度用完了，12月26日 上午8:51 恢復')).toBeVisible();
  });

  it('say only that the limit is used up when nothing said until when', async () => {
    patchChat(TAB, { waiting: KEPT, usageLimit: { window: null, resetsAt: null } });
    const { region } = await list();
    expect(within(region).getByText('額度用完了')).toBeVisible();
    expect(within(region).getByText('2 則訊息先留著，不會自動送出')).toBeVisible();
  });

  it('say that there is room again once the time has come, and are still not sent', async () => {
    patchChat(TAB, { waiting: KEPT, usageLimit: { window: 'five_hour', resetsAt: NOW + 60_000 } });
    const { region, onSendNow } = await list();
    expect(announce).not.toHaveBeenCalled();
    act(() => vi.advanceTimersByTime(45_000));
    expect(within(region).queryByText('現在可以送出了')).toBeNull();
    act(() => vi.advanceTimersByTime(30_000));
    expect(within(region).getByText('現在可以送出了')).toBeVisible();
    expect(within(region).getByText(UNSENT)).toBeVisible();
    expect(within(region).getByRole('button', { name: '立即送出' })).toHaveAttribute(
      'data-primary',
      'true',
    );
    expect(announce).toHaveBeenCalledExactlyOnceWith(`現在可以送出了 ${UNSENT}`);
    expect(onSendNow).not.toHaveBeenCalled();
    // Said once: no clock goes on after that.
    act(() => vi.advanceTimersByTime(HOUR_MS));
    expect(announce).toHaveBeenCalledTimes(1);
  });

  it('say that the next message takes them along, but only once there is room again', async () => {
    const resetsAt = NOW + 60_000;
    patchChat(TAB, { waiting: KEPT, usageLimit: { window: 'five_hour', resetsAt } });
    const { region } = await list();
    expect(region).not.toHaveTextContent('一起送出');
    act(() => vi.advanceTimersByTime(75_000));
    expect(region).toHaveTextContent('再送一則時會一起送出');
    // Each has both ways out that the words name.
    for (const row of within(region).getAllByRole('listitem')) {
      expect(within(row).getByRole('button', { name: '收回' })).toBeInTheDocument();
      expect(within(row).getByRole('button', { name: '刪除' })).toBeInTheDocument();
    }
  });

  it.each(LANGUAGES)('name the ways out as their buttons do in %s', (language) => {
    const t = i18n.getFixedT(language);
    const words = t('chat.limit.unsent', { count: 2 }).toLowerCase();
    expect(words).toContain(t('chat.queue.takeBack').toLowerCase());
    expect(words).toContain(t('chat.queue.discard').toLowerCase());
  });

  it('are told of as the turn ends, before the desktop’s frame says so too', async () => {
    patchChat(TAB, { waiting: [entry('a'), entry('b')], isRunning: true });
    const { region } = await list();
    const limit = { window: 'five_hour', resetsAt: NOW + HOUR_MS };
    const items = [{ kind: 'notice', id: 'e1', code: 'turn_error', detail: '', limit }] as const;
    act(() => patchChat(TAB, { waiting: KEPT, isRunning: false, items }));
    expect(within(region).queryByText('沒有送出')).toBeNull();
    expect(within(region).getByText('5 小時額度用完了，上午10:00 恢復')).toBeVisible();
    act(() => patchChat(TAB, { usageLimit: { ...limit } }));
    expect(announce).toHaveBeenCalledExactlyOnceWith('2 則訊息先留著，不會自動送出');
  });
});
