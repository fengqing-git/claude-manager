import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { queryKeys } from '@/ipc/queryKeys';
import type { DiskMoveOutcome, InstanceState, InstanceStatus, Notice } from '@/ipc/types';
import { daemonFeed } from '@/test/daemonFeed';
import { idleAccount, sampleDiskLocations, stubDisks } from '@/test/disks';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { forgetMoveEnd } from './moveEnds';
import { useDiskMoveToasts } from './useDiskMoveToasts';

const GB = 1_000_000_000;
const T7 = '/Volumes/T7/Claude Manager Linux';
const work = idleAccount('work');
const instance = work.instance.id;
const home = sampleDiskLocations([work]);
const full: DiskMoveOutcome = {
  kind: 'failed',
  error: {
    code: 'disk_move_failed',
    message: 'disk full',
    params: { account: 'claude1', path: T7, reason: 'target_full' },
  },
};

function Listener() {
  useDiskMoveToasts();
  return null;
}

async function listen() {
  const disks = stubDisks({ locations: home, accounts: [work] });
  const feed = daemonFeed(disks.connection);
  const view = renderWithProviders(<Listener />, { connection: disks.connection });
  await act(() => feed.ready);
  await waitFor(() => expect(view.queryClient.getQueryData(queryKeys.diskLocations)).toBeDefined());
  const ended = (outcome: DiskMoveOutcome, to = T7) =>
    feed.send({
      event: 'instance.moveDisk.ended',
      data: { instance, from: to === T7 ? home.default.path : T7, to, outcome },
    });
  const notice = (data: Omit<Notice, 'instance'> & Partial<Notice>) =>
    feed.send({ event: 'notice', data: { instance: null, ...data } });
  return { ...disks, ...view, feed, ended, notice };
}

async function toast(title: string) {
  const region = await screen.findByRole('region', { name: '通知' });
  const found = (await within(region).findByText(title)).closest('[role="alertdialog"]');
  if (!(found instanceof HTMLElement)) throw new Error('no toast');
  return within(found);
}

afterEach(() => {
  toastQueue.clear();
  forgetMoveEnd(instance);
});

describe('how a move ended', () => {
  it('says where the account is and what room came free', async () => {
    const { ended, unmount } = await listen();
    ended({ kind: 'moved', freed: 12 * GB });
    const said = await toast('「Work」已搬到 /Volumes/T7/Claude Manager Linux');
    expect(said.getByText('「這台 Mac」空出 12 GB')).toBeVisible();
    unmount();
  });

  it('names the default place rather than its long path', async () => {
    const { ended, unmount } = await listen();
    ended({ kind: 'moved', freed: 12 * GB }, home.default.path);
    const said = await toast('「Work」已搬到預設位置');
    expect(said.getByText('「T7」空出 12 GB')).toBeVisible();
    unmount();
  });

  it('says that the old files are still there only when they are', async () => {
    const { feed, ended, unmount } = await listen();
    ended({ kind: 'moved', freed: 0 });
    const plain = await toast('「Work」已搬到 /Volumes/T7/Claude Manager Linux');
    expect(plain.queryByText('原來的檔案還沒能刪除，先留在原位置。')).toBeNull();
    toastQueue.clear();
    feed.status(work, { oldDisk: { path: home.default.path, bytes: GB, canGoBack: false } });
    ended({ kind: 'moved', freed: 0 });
    const kept = await toast('「Work」已搬到 /Volumes/T7/Claude Manager Linux');
    expect(kept.getByText('原來的檔案還沒能刪除，先留在原位置。')).toBeVisible();
    unmount();
  });

  it('says when the start that proves the new place is still to come', async () => {
    const { feed, ended, unmount } = await listen();
    feed.status(work, { oldDisk: { path: home.default.path, bytes: 9 * GB, canGoBack: true } });
    ended({
      kind: 'notChecked',
      error: { code: 'busy', message: 'no memory to check with' },
    });
    const said = await toast('「Work」已搬到 /Volumes/T7/Claude Manager Linux');
    expect(said.getByText('還沒能啟動確認，原位置的 9 GB 會在下次成功啟動後刪除。')).toBeVisible();
    unmount();
  });

  it('opens the sheet again after a move that failed, which goes on saying why', async () => {
    const { ended, user, unmount } = await listen();
    ended(full);
    const said = await toast('「Work」沒有搬過去');
    expect(said.getByText(/搬移時「T7」寫滿了/)).toBeVisible();
    await user.click(said.getByRole('button', { name: '再搬一次' }));
    const sheet = within(await screen.findByRole('dialog', { name: '搬移「Work」的沙箱' }));
    expect(sheet.getByText(/搬移時「T7」寫滿了/)).toBeVisible();
    unmount();
  });

  it('goes back from the toast when the account could not start', async () => {
    const { ended, user, paramsOf, unmount } = await listen();
    ended({ kind: 'startFailed', error: { code: 'vm_start_failed', message: 'no' } });
    const said = await toast('「Work」在新位置沒能啟動');
    await user.click(said.getByRole('button', { name: '搬回原位置' }));
    expect(paramsOf('instance.moveDisk.back')).toEqual([{ instance }]);
    expect(await screen.findByText('「Work」已搬回原位置')).toBeVisible();
    unmount();
  });

  it('says that a cancelled move changed nothing', async () => {
    const { ended, unmount } = await listen();
    ended({ kind: 'cancelled' });
    await toast('已取消搬移，「Work」還在原位置');
    unmount();
  });
});

describe('how long that stays', () => {
  const MOVED = '「Work」已搬到 /Volumes/T7/Claude Manager Linux';
  const moving: InstanceState = { kind: 'moving', to: T7, stage: 'copying', stages: ['copying'] };
  const shown = () => toastQueue.visibleToasts.map(({ content }) => content.title);
  const minutes = (count: number) => act(() => vi.advanceTimersByTime(count * 60_000));

  async function later() {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const kit = await listen();
    vi.useFakeTimers();
    return kit;
  }

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('is until somebody came back to read it, when it went well', async () => {
    const { ended, unmount } = await later();
    ended({ kind: 'moved', freed: 12 * GB });
    minutes(30);
    expect(shown()).toEqual([MOVED]);
    fireEvent.keyDown(document.body, { key: 'a' });
    minutes(1);
    expect(shown()).toEqual([]);
    unmount();
  });

  it('is until it is put away, when it did not', async () => {
    const { ended, unmount } = await later();
    ended(full);
    fireEvent.keyDown(document.body, { key: 'a' });
    minutes(30);
    expect(shown()).toEqual(['「Work」沒有搬過去']);
    unmount();
  });

  it('is until the account moves again, however the state and the end come apart', async () => {
    const { feed, ended, unmount } = await listen();
    feed.status(work, { state: moving });
    ended(full);
    feed.status(work, { state: moving });
    expect(shown()).toEqual(['「Work」沒有搬過去']);
    feed.status(work, { state: { kind: 'stopped' } });
    feed.status(work, { state: { kind: 'running' } });
    expect(shown()).toEqual(['「Work」沒有搬過去']);
    feed.status(work, { state: moving });
    expect(shown()).toEqual([]);
    ended({ kind: 'moved', freed: 12 * GB });
    expect(shown()).toEqual([MOVED]);
    unmount();
  });

  const oldDisk = { path: home.default.path, bytes: GB, canGoBack: true };
  it.each<[string, Partial<InstanceStatus>]>([
    ['starts there after all', { state: { kind: 'running' }, oldDisk }],
    ['went back', { state: { kind: 'stopped' } }],
  ])('is until an account that could not start %s', async (_, patch) => {
    const { feed, ended, unmount } = await listen();
    feed.status(work, { oldDisk });
    ended({ kind: 'startFailed', error: { code: 'vm_start_failed', message: 'no' } });
    feed.status(work, { state: { kind: 'stopped' }, oldDisk });
    expect(shown()).toEqual(['「Work」在新位置沒能啟動']);
    feed.status(work, patch);
    expect(shown()).toEqual([]);
    unmount();
  });

  it('is no longer than the account itself', async () => {
    const { feed, ended, unmount } = await listen();
    ended(full);
    expect(shown()).toHaveLength(1);
    feed.send({ event: 'instance.removed', data: { id: instance } });
    expect(shown()).toEqual([]);
    unmount();
  });
});

describe('what the background service found out by itself', () => {
  it('offers a move again that a restart cut off', async () => {
    const { notice, user, unmount } = await listen();
    notice({ code: 'disk_move_unfinished', instance, params: { path: T7 } });
    const said = await toast('上次搬移「Work」沒有完成');
    expect(said.getByText('帳號還在原位置。')).toBeVisible();
    await user.click(said.getByRole('button', { name: '再搬一次' }));
    expect(await screen.findByRole('dialog', { name: '搬移「Work」的沙箱' })).toBeVisible();
    unmount();
  });

  it('names what is left on a disk that is away, and what became of it', async () => {
    const { notice, unmount } = await listen();
    const params = { path: T7, accounts: 'Old\n舊帳號' };
    notice({ code: 'disk_leftover', params });
    const kept = await toast('「Old」、「舊帳號」的沙箱還留在「T7」上');
    expect(kept.getByText('下次接上這個磁碟時會自動刪除。')).toBeVisible();
    notice({ code: 'disk_leftover_removed', params: { ...params, bytes: String(7 * GB) } });
    await toast('「Old」、「舊帳號」留在「T7」的沙箱已刪除，空出 7 GB');
    unmount();
  });
});
