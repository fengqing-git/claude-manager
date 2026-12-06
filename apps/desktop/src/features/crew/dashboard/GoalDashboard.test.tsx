import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { latestMockCrew } from '@/ipc/mock/crew';
import { crewIds } from '@/ipc/mock/crew/samples';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { crewMock, resetCrew, useSampleProject } from '../lineup/testKit';
import { GoalDashboard } from './GoalDashboard';

function Live() {
  const project = useSampleProject();
  if (!project) return null;
  return (
    <>
      <h1>{project.id}</h1>
      <GoalDashboard project={project} />
    </>
  );
}

async function open({ showOps = true } = {}) {
  const { connection, call } = crewMock();
  if (showOps) latestMockCrew()?.showOps();
  const view = renderWithProviders(<Live />, { connection, path: '/team', route: '/team' });
  await screen.findByRole('heading', { name: crewIds.app });
  return { ...view, connection, call };
}

const findBand = () => screen.findByRole('region', { name: '儀表板' });

afterEach(() => {
  for (const toast of [...toastQueue.visibleToasts]) toastQueue.replace(toast.key);
  resetCrew();
});

describe('儀表板', () => {
  it('shows the status and each number with how it moved since yesterday', async () => {
    const view = await open();
    const band = await findBand();
    expect(band).toHaveTextContent('綠燈');
    expect(within(band).getAllByRole('listitem')).toHaveLength(5);
    const tile = (name: string) => within(band).getByRole('button', { name });
    const merged = tile('今天合併：12 個任務，比昨天 +3');
    expect(within(merged).getByText('+3')).toHaveAttribute('data-tone', 'ok');
    expect(within(tile('合併佇列：4 個任務，比昨天 -1')).getByText('-1')).toHaveAttribute(
      'data-tone',
      'ok',
    );
    expect(within(tile('測試覆蓋率：81.4%，比昨天 -0.5')).getByText('-0.5')).toHaveAttribute(
      'data-tone',
      'danger',
    );
    expect(tile('安裝包大小：1.2萬 KB，比昨天 +170')).toHaveTextContent('1.2萬');
    expect(within(tile('開著的 PR：7，比昨天 0')).getByText('0')).toHaveAttribute(
      'data-tone',
      'neutral',
    );
    expect(band).toHaveTextContent(/\d{2}:\d{2} 更新/);
    view.unmount();
  });

  it('opens a number’s last 30 days, as a chart or as a table', async () => {
    const view = await open();
    const band = await findBand();
    await view.user.click(within(band).getByRole('button', { name: /^今天合併：/ }));
    const detail = await screen.findByRole('dialog', { name: '今天合併' });
    expect(detail).toHaveTextContent('比昨天 +3');
    expect(detail).toHaveTextContent('越高越好');
    const chart = within(detail).getByRole('slider', { name: '最近 30 天' });
    expect(chart).toHaveAttribute('aria-valuetext', expect.stringMatching(/：12 個任務$/));
    await view.user.click(chart);
    await view.user.keyboard('{ArrowLeft}');
    expect(chart).toHaveAttribute('aria-valuetext', expect.stringMatching(/：9 個任務$/));
    expect(detail).not.toHaveTextContent('比昨天 +3');
    await view.user.click(within(detail).getByRole('radio', { name: '表格' }));
    const table = within(detail).getByRole('table', { name: '最近 30 天' });
    // A row for each of the 27 days read, under the head's.
    expect(within(table).getAllByRole('row')).toHaveLength(28);
    expect(within(table).getAllByRole('row')[1]).toHaveTextContent('12 個任務');
    view.unmount();
  });

  it('says what went wrong, and opens the command to fix it', async () => {
    const view = await open();
    const band = await findBand();
    await view.user.click(within(band).getByRole('button', { name: '1 個問題' }));
    const problems = await screen.findByRole('dialog', { name: '上次讀取的問題' });
    expect(problems).toHaveTextContent('第 6 項沒有顯示：value 缺少或不是數字。');
    await view.user.click(within(problems).getByRole('button', { name: '編輯指令' }));
    const sheet = await screen.findByRole('dialog', { name: '儀表板指令' });
    expect(within(sheet).getByRole('textbox', { name: '指令' })).toHaveValue(
      'scripts/dashboard.sh',
    );
    view.unmount();
  });

  it('runs the command again when asked', async () => {
    const view = await open();
    const band = await findBand();
    await view.user.click(within(band).getByRole('button', { name: '立即讀取' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.dashboard', {
        project: crewIds.app,
        refresh: true,
      }),
    );
    expect(await within(band).findByText('正在讀取…')).toBeInTheDocument();
    view.unmount();
  });

  it('shows nothing, and asks nothing, until the project has a command', async () => {
    const view = await open({ showOps: false });
    expect(screen.queryByRole('region', { name: '儀表板' })).toBeNull();
    expect(view.call).not.toHaveBeenCalledWith('crew.dashboard', expect.anything());
    await view.connection.client.call('crew.updateProject', {
      project: crewIds.app,
      dashboardCommand: 'scripts/dashboard.sh',
    });
    expect(await findBand()).toHaveTextContent('今天合併');
    view.unmount();
  });
});
