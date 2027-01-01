import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockConnection } from '@/ipc/mock';
import { latestMockCrew } from '@/ipc/mock/crew';
import { crewIds } from '@/ipc/mock/crew/samples';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { crewMock, resetCrew, useSampleProject } from '../lineup/testKit';
import { trayOf } from '../model/inbox';
import { DailyEntry } from './DailyEntry';

function Live() {
  const project = useSampleProject();
  return project ? <DailyEntry project={project} /> : null;
}

async function open(prepare?: (connection: MockConnection) => void) {
  const { connection, call } = crewMock();
  latestMockCrew()?.showOps();
  prepare?.(connection);
  const view = renderWithProviders(<Live />, { connection, path: '/team', route: '/team' });
  await view.user.click(await screen.findByRole('button', { name: '今日摘要' }));
  const sheet = await screen.findByRole('dialog', { name: '每日摘要' });
  return { ...view, connection, call, sheet };
}

// The sample day's entries are some hours old: just after midnight they would be yesterday's.
beforeEach(() => {
  const noon = new Date();
  noon.setHours(12, 0, 0, 0);
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(noon);
});

afterEach(() => {
  vi.useRealTimers();
  for (const toast of [...toastQueue.visibleToasts]) toastQueue.replace(toast.key);
  resetCrew();
});

describe('每日摘要', () => {
  it('shows what waits for the person and each sign-in’s usage', async () => {
    const view = await open();
    const needs = await within(view.sheet).findByRole('region', { name: /^等你決定/ });
    expect(needs).toHaveTextContent('要你核准一個指令');
    expect(needs).toHaveTextContent('駕駛員的對話裡有問題等你回答');
    expect(view.sheet).toHaveTextContent('整合測試失敗：audit_log_keeps_the_ip');
    const quota = within(view.sheet).getByRole('region', { name: '額度' });
    expect(quota).toHaveTextContent('額度快滿，新任務先等著');
    await view.user.click(within(quota).getByRole('button', { name: /照樣開始新任務$/ }));
    await waitFor(() => expect(view.call).toHaveBeenCalledWith('crew.endRest', expect.any(Object)));
    await waitFor(() => expect(quota).not.toHaveTextContent('額度快滿'));
    view.unmount();
  });

  it('has no reading of an account that is paid by use', async () => {
    const view = await open((connection) => connection.scenarios.engines(2, 'cliApi'));
    const quota = await within(view.sheet).findByRole('region', { name: '額度' });
    const rows = within(quota).getAllByRole('listitem');
    const personal = rows.find((row) => row.textContent?.startsWith('Personal'));
    await waitFor(() => expect(personal).toHaveTextContent('用的是 API，沒有方案額度'));
    expect(personal).not.toHaveTextContent('%');
    expect(rows.some((row) => row.textContent?.includes('%'))).toBe(true);
    view.unmount();
  });

  it('lists what the tray lists, a hand-in to mark by hand among it', async () => {
    const view = await open();
    const { client } = view.connection;
    const { items } = await client.call('crew.inbox', { project: crewIds.app });
    const { tasks } = await client.call('crew.tasks', { project: crewIds.app });
    const tray = trayOf(items, tasks);
    expect(tray.length).toBeGreaterThan(items.length);
    const needs = await within(view.sheet).findByRole('region', { name: /^等你決定/ });
    await waitFor(() => expect(within(needs).getAllByRole('listitem')).toHaveLength(tray.length));
    expect(within(needs).getByRole('button', { name: /帳號鎖定通知/ })).toHaveTextContent(
      '已交件，等你合併',
    );
    view.unmount();
  });

  it('shows yesterday on its own', async () => {
    const view = await open();
    await view.user.click(within(view.sheet).getByRole('radio', { name: '昨天' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.digest', {
        project: expect.any(String),
        day: 'yesterday',
      }),
    );
    expect(within(view.sheet).queryByRole('region', { name: '額度' })).toBeNull();
    view.unmount();
  });
});
