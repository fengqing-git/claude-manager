import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { latestMockCrew } from '@/ipc/mock/crew';
import { crewIds } from '@/ipc/mock/crew/samples';
import type { CrewProject } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { crewMock, resetCrew, useSampleProject } from '../../lineup/testKit';
import { ProjectSheet } from '../ProjectSheet';

function Live() {
  const project = useSampleProject();
  return project ? <ProjectSheet project={project} isOpen onOpenChange={() => {}} /> : null;
}

async function open({ showOps = false } = {}) {
  const { connection } = crewMock();
  if (showOps) latestMockCrew()?.showOps();
  const view = renderWithProviders(<Live />, { connection, path: '/team', route: '/team' });
  await screen.findByRole('dialog', { name: '專案設定' });
  const row = () =>
    within(screen.getByRole('region', { name: '交件、權限、機器與儀表板' })).getByRole('button', {
      name: /^儀表板指令/,
    });
  const project = async () =>
    (await connection.client.call('crew.projects', null)).find(
      (each) => each.id === crewIds.app,
    ) as CrewProject;
  return { ...view, row, project };
}

afterEach(() => {
  for (const toast of [...toastQueue.visibleToasts]) toastQueue.replace(toast.key);
  resetCrew();
});

describe('儀表板指令', () => {
  it('saves the command, after saying when it runs and what it prints', async () => {
    const view = await open();
    expect(view.row()).toHaveTextContent('未設定');
    await view.user.click(view.row());
    const sheet = await screen.findByRole('dialog', { name: '儀表板指令' });
    expect(sheet).toHaveTextContent('每 10 分鐘會用你的身分在這台電腦上執行一次');
    expect(sheet).toHaveTextContent('git hooks、git 設定和腳本，帳號的沙箱改得到');
    expect(sheet).toHaveTextContent('"metrics"');
    expect(sheet).toHaveTextContent('最多 12 項，輸出最多 16 KiB。');
    const field = within(sheet).getByRole('textbox', { name: '指令' });
    // The sample is outside the project, where no member changes what runs as the person.
    expect(field).toHaveAttribute('placeholder', '/usr/local/bin/project-dashboard');
    expect(field).toHaveAccessibleDescription(
      '請填專案以外、成員改不到的完整路徑。專案裡的腳本成員改得到，改過的內容 10 分鐘內就會用你的身分執行。',
    );
    const save = within(sheet).getByRole('button', { name: '儲存' });
    expect(save).toBeDisabled();
    await view.user.type(field, '/usr/local/bin/project-dashboard');
    await view.user.click(save);
    await waitFor(async () =>
      expect((await view.project()).dashboardCommand).toBe('/usr/local/bin/project-dashboard'),
    );
    await waitFor(() => expect(view.row()).toHaveTextContent('已設定'));
    view.unmount();
  });

  it('takes the command away', async () => {
    const view = await open({ showOps: true });
    expect(view.row()).toHaveTextContent('已設定');
    await view.user.click(view.row());
    const sheet = await screen.findByRole('dialog', { name: '儀表板指令' });
    await view.user.click(within(sheet).getByRole('button', { name: '移除指令' }));
    await waitFor(async () => expect((await view.project()).dashboardCommand).toBeUndefined());
    await waitFor(() => expect(view.row()).toHaveTextContent('未設定'));
    view.unmount();
  });
});
