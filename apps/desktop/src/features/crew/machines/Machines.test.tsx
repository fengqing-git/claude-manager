import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { latestMockCrew, type MockCrew } from '@/ipc/mock/crew';
import { HOME } from '@/ipc/mock/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { crewMock, resetCrew, useSampleProject } from '../lineup/testKit';
import { MachinesEntry } from './MachinesEntry';

function Live() {
  const project = useSampleProject();
  return project ? <MachinesEntry project={project} /> : null;
}

async function open(prepare?: (crew: MockCrew) => void) {
  const { connection, call } = crewMock();
  const crew = latestMockCrew();
  crew?.showOps();
  if (crew) prepare?.(crew);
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

  it('says how many members’ conversations are open of their limit, and who waits', async () => {
    const view = await open();
    const name = '這台電腦的成員對話';
    const chats = await within(view.sheet).findByRole('region', { name });
    expect(chats).toHaveTextContent('所有專案共用，上限和你自己的對話分開算');
    const meter = within(chats).getByRole('meter', { name });
    expect(meter).toHaveAttribute('aria-valuenow', '64');
    expect(meter).toHaveAttribute('aria-valuetext', '64/64 在用');
    expect(chats).toHaveTextContent('1 個任務在等');
    view.unmount();
  });

  it('says nothing about waiting while no task waits', async () => {
    const view = await open((crew) => {
      crew.chatSeats = { inUse: 9, limit: 64, waiting: 0 };
    });
    const chats = await within(view.sheet).findByRole('region', { name: '這台電腦的成員對話' });
    expect(chats).toHaveTextContent('9/64 在用');
    expect(chats).not.toHaveTextContent('在等');
    view.unmount();
  });

  it('leaves the conversations out where the daemon does not tell them', async () => {
    const view = await open((crew) => {
      crew.chatSeats = null;
    });
    await within(view.sheet).findByRole('region', { name: '這台電腦的建置名額' });
    expect(within(view.sheet).queryByRole('region', { name: '這台電腦的成員對話' })).toBeNull();
    view.unmount();
  });

  it('tells a job’s process and copies where its log file is', async () => {
    const view = await open();
    const jobs = await within(view.sheet).findByRole('region', { name: '背景作業' });
    const [running, ended] = await within(jobs).findAllByRole('listitem');
    if (!running || !ended) throw new Error('no jobs');
    expect(running).toHaveTextContent('程序 48213');
    // Once it exited, its number may name another process.
    expect(ended).not.toHaveTextContent('程序');
    await view.user.click(within(running).getByRole('button', { name: '指令與輸出' }));
    const log = `${HOME}/Library/Application Support/dev.zoe.claude-manager.dev/jobs/j00001.log`;
    expect(within(running).getByText(log.replace(HOME, '~'))).toBeVisible();
    const copy = vi.spyOn(view.connection.host, 'copyText');
    await view.user.click(within(running).getByRole('button', { name: '複製記錄檔路徑' }));
    expect(copy).toHaveBeenCalledWith(log);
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
    expect(jobs).toHaveTextContent('已停止');
    expect(jobs).not.toHaveTextContent('失敗');
    view.unmount();
  });
});
