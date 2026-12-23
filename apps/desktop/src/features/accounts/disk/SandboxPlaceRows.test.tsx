import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { apiError } from '@/ipc/errors';
import { useInstanceById } from '@/ipc/queries';
import type { DiskLocations, InstanceState, InstanceStatus } from '@/ipc/types';
import { daemonFeed } from '@/test/daemonFeed';
import { idleAccount, sampleDiskLocations, stubDisks } from '@/test/disks';
import { renderWithProviders } from '@/test/renderWithProviders';
import { LiveRegion } from '@/ui/LiveRegion';
import { SandboxPlaceRows } from './SandboxPlaceRows';

const GB = 1_000_000_000;
const T7 = '/Volumes/T7/Claude Manager Linux';
const work = idleAccount('work');
const instance = work.instance.id;
const home = sampleDiskLocations([work]);
const onT7: DiskLocations = {
  default: { ...home.default, accounts: [] },
  locations: [{ id: 't7', path: T7, availableBytes: 410 * GB, accounts: home.default.accounts }],
};

function renderRows(status: Partial<InstanceStatus> = {}, locations = home) {
  const view = { ...work, status: { ...work.status, ...status } };
  const disks = stubDisks({ locations, accounts: [view] });
  return {
    ...disks,
    ...renderWithProviders(<SandboxPlaceRows view={view} />, { connection: disks.connection }),
  };
}

/** The account as the background service tells it. */
function Told() {
  const view = useInstanceById(instance);
  return view ? <SandboxPlaceRows view={view} /> : null;
}

const button = (name: string) => screen.findByRole('button', { name });

describe('where an account’s sandbox is', () => {
  it('names the default place and spells another one out, each with its size', async () => {
    const first = renderRows();
    expect(await screen.findByText('預設位置 · 10 GB')).toBeVisible();
    first.unmount();
    const second = renderRows({}, onT7);
    expect(await screen.findByText('/Volumes/T7/Claude Manager Linux · 10 GB')).toBeVisible();
    second.unmount();
  });

  it('opens the sheet that moves it', async () => {
    const { user, unmount } = renderRows();
    await user.click(await button('搬移…'));
    expect(await screen.findByRole('dialog', { name: '搬移「Work」的沙箱' })).toBeVisible();
    unmount();
  });

  it.each<InstanceState>([
    { kind: 'starting', phase: 'startingLinux' },
    { kind: 'running' },
    { kind: 'stopping' },
  ])('asks to stop a $kind account first', async (state) => {
    const { unmount } = renderRows({ state });
    expect(await button('搬移…')).toBeDisabled();
    expect(screen.getByText('先停止帳號並關閉工作階段')).toBeVisible();
    unmount();
  });

  it('shows the way to a move under way', async () => {
    const { user, unmount } = renderRows({
      state: { kind: 'moving', to: T7, stage: 'copying', stages: ['copying', 'switching'] },
    });
    expect(await screen.findByText('正在搬到 /Volumes/T7/Claude Manager Linux')).toBeVisible();
    await user.click(await button('檢視進度'));
    expect(await screen.findByRole('list', { name: '搬移步驟' })).toBeVisible();
    unmount();
  });

  it('says so when the disk is away, and cannot move then', async () => {
    const { unmount } = renderRows(
      { diskMissing: { path: T7, cause: 'notConnected', since: '2026-01-02T03:04:05Z' } },
      onT7,
    );
    expect(await screen.findByText('磁碟未連接')).toBeVisible();
    expect(await button('搬移…')).toBeDisabled();
    unmount();
  });
});

describe('what a move left behind', () => {
  const oldDisk = { path: home.default.path, bytes: 23 * GB, canGoBack: true };

  it('goes back, or is deleted before the account has started there', async () => {
    const { user, paramsOf, unmount } = renderRows({ oldDisk }, onT7);
    expect(await screen.findByText('原位置還留著 23 GB')).toBeVisible();
    expect(screen.getByText('下次成功啟動後會自動刪除')).toBeVisible();
    expect(await button('搬移…')).toBeDisabled();
    expect(screen.getByText('在新位置啟動過後才能再搬')).toBeVisible();
    await user.click(await button('搬回原位置'));
    await waitFor(() => expect(paramsOf('instance.moveDisk.back')).toEqual([{ instance }]));
    unmount();
  });

  it('asks before deleting it, and says what that ends', async () => {
    const { user, paramsOf, unmount } = renderRows({ oldDisk }, onT7);
    await user.click(await button('現在刪除'));
    const dialog = within(
      await screen.findByRole('alertdialog', { name: '要刪除原位置的 23 GB 嗎？' }),
    );
    expect(dialog.getByText('刪除後就不能搬回原位置了。')).toBeVisible();
    expect(dialog.getByRole('button', { name: '取消' })).toHaveFocus();
    await user.click(dialog.getByRole('button', { name: '現在刪除' }));
    expect(paramsOf('instance.moveDisk.removeOld')).toEqual([{ instance }]);
    expect(await screen.findByText('已刪除原位置的檔案，空出 23 GB')).toBeVisible();
    unmount();
  });

  it('hands the keyboard on when what was deleted is gone', async () => {
    const view = { ...work, status: { ...work.status, oldDisk } };
    const { connection } = stubDisks({ locations: onT7, accounts: [view] });
    const feed = daemonFeed(connection);
    const { user, unmount } = renderWithProviders(<Told />, { connection });
    await act(() => feed.ready);
    await user.click(await button('現在刪除'));
    const dialog = within(await screen.findByRole('alertdialog', { name: /^要刪除/ }));
    await user.click(dialog.getByRole('button', { name: '現在刪除' }));
    expect(await screen.findByText('已刪除原位置的檔案，空出 23 GB')).toBeVisible();
    feed.status(work, {});
    await waitFor(() => expect(screen.getByRole('button', { name: '搬移…' })).toHaveFocus());
    expect(screen.queryByText('原位置還留著 23 GB')).toBeNull();
    unmount();
  });

  it('says that the files stay when they could not be deleted', async () => {
    const view = { ...work, status: { ...work.status, oldDisk } };
    const { connection } = stubDisks({
      locations: onT7,
      accounts: [view],
      kept: apiError('internal', 'could not delete the files a disk move left'),
    });
    const { user, unmount } = renderWithProviders(<SandboxPlaceRows view={view} />, { connection });
    await user.click(await button('現在刪除'));
    const dialog = within(await screen.findByRole('alertdialog', { name: /^要刪除/ }));
    await user.click(dialog.getByRole('button', { name: '現在刪除' }));
    expect(await dialog.findByText('原位置的檔案沒能刪除')).toBeVisible();
    expect(dialog.getByText(/帳號不受影響，這些檔案先留在原位置，之後會自動再試。$/)).toBeVisible();
    unmount();
  });

  it('says why it is not deleted when another computer turns out to have used the disk', async () => {
    const waiting = { ...oldDisk, canGoBack: false };
    const view = { ...work, status: { ...work.status, oldDisk: waiting } };
    const { connection } = stubDisks({
      locations: onT7,
      accounts: [view],
      kept: apiError('internal', 'could not delete the files a disk move left', {
        reason: 'used_elsewhere',
      }),
    });
    const feed = daemonFeed(connection);
    const { user, unmount } = renderWithProviders(<Told />, { connection });
    await act(() => feed.ready);
    await user.click(await button('現在刪除'));
    const asked = within(await screen.findByRole('alertdialog', { name: /^要刪除/ }));
    await user.click(asked.getByRole('button', { name: '現在刪除' }));
    const dialog = within(await screen.findByRole('alertdialog', { name: '原位置的檔案沒能刪除' }));
    expect(
      dialog.getByText(/^搬走以後，別的電腦用過原來的磁碟，.*所以留著不刪。帳號不受影響。$/),
    ).toBeVisible();
    expect(dialog.queryByRole('button', { name: '現在刪除' })).toBeNull();
    const close = dialog.getByRole('button', { name: '關閉' });
    await waitFor(() => expect(close).toHaveFocus());
    // The account's status says so as well by then, and its button goes behind the dialog.
    feed.status(work, { oldDisk: { ...waiting, isUsedElsewhere: true } });
    await user.click(close);
    expect(await screen.findByText(/別的電腦用過原來的磁碟，.*所以不會刪除。$/)).toBeVisible();
    expect(screen.queryByRole('button', { name: '現在刪除' })).toBeNull();
    await waitFor(() => expect(screen.getByRole('button', { name: '搬移…' })).toHaveFocus());
    unmount();
  });

  it('offers no way to delete what another computer has used, and says what going back means', async () => {
    const theirs = { ...oldDisk, isUsedElsewhere: true };
    const back = '如果搬回原位置，帳號會接著用那些檔案。';
    const first = renderRows({ oldDisk: theirs }, onT7);
    expect(await screen.findByText(/別的電腦用過原來的磁碟，.*所以不會刪除。$/)).toBeVisible();
    expect(screen.getByText(back)).toBeVisible();
    expect(await button('搬回原位置')).toBeEnabled();
    expect(screen.queryByRole('button', { name: '現在刪除' })).toBeNull();
    expect(screen.queryByRole('button', { name: '知道了' })).toBeNull();
    first.unmount();
    const second = renderRows({ oldDisk: { ...theirs, canGoBack: false } }, onT7);
    expect(await screen.findByText(/別的電腦用過原來的磁碟，.*所以不會刪除。$/)).toBeVisible();
    expect(screen.queryByText(back)).toBeNull();
    expect(screen.queryByRole('button', { name: '搬回原位置' })).toBeNull();
    expect(await button('知道了')).toBeEnabled();
    second.unmount();
  });

  describe('that another computer has used for good', () => {
    const theirs = { ...oldDisk, canGoBack: false, isUsedElsewhere: true };
    const row = '原位置還留著 23 GB';

    async function renderTold(state: InstanceState) {
      const view = { ...work, status: { ...work.status, state, oldDisk: theirs } };
      const { connection, paramsOf } = stubDisks({ locations: onT7, accounts: [view] });
      const feed = daemonFeed(connection);
      const rendered = renderWithProviders(
        <>
          <Told />
          <LiveRegion />
        </>,
        { connection },
      );
      await act(() => feed.ready);
      /** What the daemon says once it has forgotten them. */
      const forgets = () => feed.status(view, { oldDisk: undefined });
      return { ...rendered, paramsOf, forgets };
    }

    it('goes from the page once the person knows, and says that the files stay', async () => {
      const { user, paramsOf, forgets, unmount } = await renderTold({ kind: 'stopped' });
      const known = await button('知道了');
      expect(known).toHaveAccessibleDescription(
        /^原位置還留著\s23\sGB 搬走以後，.*所以不會刪除。$/,
      );
      act(() => known.focus());
      await user.keyboard('{Enter}');
      expect(paramsOf('instance.moveDisk.keepOld')).toEqual([{ instance }]);
      expect(paramsOf('instance.moveDisk.removeOld')).toEqual([]);
      expect(await screen.findByText('已不再顯示，檔案還留在原位置')).toBeInTheDocument();
      forgets();
      await waitFor(() => expect(screen.getByRole('button', { name: '搬移…' })).toHaveFocus());
      expect(screen.queryByText(row)).toBeNull();
      unmount();
    });

    it('hands the keyboard to where the sandbox is while it can’t be moved', async () => {
      const { user, forgets, unmount } = await renderTold({ kind: 'running' });
      await user.click(await button('知道了'));
      forgets();
      await waitFor(() => expect(screen.queryByText(row)).toBeNull());
      expect(await button('搬移…')).toBeDisabled();
      expect(document.activeElement).toHaveTextContent(
        /^\/Volumes\/T7\/Claude Manager Linux · 10 GB先停止帳號並關閉工作階段$/,
      );
      unmount();
    });

    it('stays on the page, with the reason, when the daemon could not forget them', async () => {
      const view = { ...work, status: { ...work.status, oldDisk: theirs } };
      const told = apiError('internal', 'could not leave the old disk of an account alone');
      const { connection } = stubDisks({ locations: onT7, accounts: [view], told });
      const { user, unmount } = renderWithProviders(<SandboxPlaceRows view={view} />, {
        connection,
      });
      await user.click(await button('知道了'));
      const why = await screen.findByText('發生了未預期的問題');
      expect(why.closest('[role="alert"]')).not.toBeNull();
      expect(screen.getByText(row)).toBeVisible();
      expect(await button('知道了')).toHaveFocus();
      unmount();
    });
  });

  it('only waits to be deleted once the account has started at the new place', async () => {
    const { user, unmount } = renderRows({ oldDisk: { ...oldDisk, canGoBack: false } }, onT7);
    expect(await screen.findByText('還沒能刪除，之後會自動再試。')).toBeVisible();
    expect(screen.queryByRole('button', { name: '搬回原位置' })).toBeNull();
    expect(await button('搬移…')).toBeEnabled();
    expect(screen.queryByText('在新位置啟動過後才能再搬')).toBeNull();
    await user.click(await button('現在刪除'));
    expect(await screen.findByText(/^帳號已經在新位置啟動過，不再用這些檔案。/)).toBeVisible();
    unmount();
  });
});
