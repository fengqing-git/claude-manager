import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { latestMockCrew } from '@/ipc/mock/crew';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { crewMock, resetCrew, useSampleProject } from '../lineup/testKit';
import { MachinesEntry } from './MachinesEntry';

function Live() {
  const project = useSampleProject();
  return project ? <MachinesEntry project={project} /> : null;
}

async function open() {
  const { connection, call } = crewMock();
  latestMockCrew()?.showOps();
  const view = renderWithProviders(<Live />, { connection, path: '/team', route: '/team' });
  const entry = await screen.findByRole('button', { name: /^機器與作業，1 個作業執行中$/ });
  await view.user.click(entry);
  const sheet = await screen.findByRole('dialog', { name: '機器與作業' });
  return { ...view, connection, call, sheet };
}

afterEach(() => {
  for (const toast of [...toastQueue.visibleToasts]) toastQueue.replace(toast.key);
  resetCrew();
});

describe('機器與作業', () => {
  it('shows this computer’s build slots, the other machines and the jobs', async () => {
    const view = await open();
    const slots = await within(view.sheet).findByRole('region', { name: '這台電腦的建置名額' });
    expect(slots).toHaveTextContent('所有帳號共用 2 個名額');
    expect(slots).toHaveTextContent('cargo test -p auth');
    expect(slots).toHaveTextContent('排隊中');
    const others = within(view.sheet).getByRole('region', { name: '其他機器' });
    expect(others).toHaveTextContent('linux-box');
    expect(others).toHaveTextContent('mac-mini');
    const jobs = within(view.sheet).getByRole('region', { name: '背景作業' });
    expect(await within(jobs).findAllByRole('listitem')).toHaveLength(3);
    expect(jobs).toHaveTextContent('失聯');
    view.unmount();
  });

  it('stops a running job once asked', async () => {
    const view = await open();
    const jobs = await within(view.sheet).findByRole('region', { name: '背景作業' });
    const stop = await within(jobs).findByRole('button', { name: /^停止「/ });
    await view.user.click(stop);
    const ask = await screen.findByRole('alertdialog', { name: '停止這個作業？' });
    await view.user.click(within(ask).getByRole('button', { name: '停止' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.stopJob', {
        project: expect.any(String),
        job: 'j00001',
      }),
    );
    await waitFor(() => expect(within(jobs).queryByRole('button', { name: /^停止「/ })).toBeNull());
    view.unmount();
  });
});
