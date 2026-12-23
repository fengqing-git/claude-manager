import { act, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, describe, expect, it } from 'vitest';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { DaemonError } from '@/ipc/errors';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import type {
  ApiError,
  DiskLocations,
  DiskMoveOutcome,
  DiskMoveStage,
  InstanceState,
} from '@/ipc/types';
import { daemonFeed } from '@/test/daemonFeed';
import { type DiskStub, idleAccount, sampleDiskLocations, stubDisks, T7_CHECK } from '@/test/disks';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { MoveDiskSheet } from './MoveDiskSheet';
import { useDiskMoveToasts } from './useDiskMoveToasts';

const GB = 1_000_000_000;
const T7 = '/Volumes/T7/Claude Manager Linux';
const work = idleAccount('work');
const instance = work.instance.id;
const home = sampleDiskLocations([work]);
const t7 = { id: 't7', path: T7, availableBytes: 410 * GB, accounts: [] };
const withT7: DiskLocations = { ...home, locations: [t7], newAccounts: 't7' };

const copying: InstanceState = {
  kind: 'moving',
  to: T7,
  stage: 'copying',
  stages: [
    'waiting',
    'preparing',
    'copying',
    'verifying',
    'switching',
    'confirming',
    'removingOld',
  ],
};
const broken: ApiError = {
  code: 'disk_move_failed',
  message: 'copy differs',
  params: { account: 'Work', path: T7, reason: 'mismatch' },
};

function Harness() {
  const [isOpen, setOpen] = useState(true);
  useDiskMoveToasts();
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        open again
      </button>
      {isOpen && <MoveDiskSheet isOpen onOpenChange={setOpen} instanceId={instance} />}
    </>
  );
}

async function openSheet(stub: Partial<DiskStub> = {}, isLinked = false) {
  const disks = stubDisks({ locations: withT7, accounts: [work], ...stub });
  const feed = daemonFeed(disks.connection);
  const view = renderWithProviders(
    <LinkedWindowProvider value={isLinked ? mockLinkedWindow() : null}>
      <Harness />
    </LinkedWindowProvider>,
    { connection: disks.connection },
  );
  await act(() => feed.ready);
  const sheet = within(await screen.findByRole('dialog', { name: '搬移「Work」的沙箱' }));
  const ended = (outcome: DiskMoveOutcome) =>
    feed.send({
      event: 'instance.moveDisk.ended',
      data: { instance, from: home.default.path, to: T7, outcome },
    });
  return { ...disks, ...view, feed, sheet, ended };
}

afterEach(() => toastQueue.clear());

describe('choosing where a sandbox goes', () => {
  it('offers the place of new accounts first, says whether it fits, and moves there', async () => {
    const { sheet, user, paramsOf, unmount } = await openSheet();
    const place = await sheet.findByRole('radio', { name: /新帳號的沙箱位置/ });
    expect(place).toBeChecked();
    expect(sheet.getByText('目前在預設位置')).toBeVisible();
    expect(sheet.getByText('需要 11 GB · 「T7」剩 410 GB')).toBeVisible();
    await user.click(sheet.getByRole('button', { name: '搬移' }));
    expect(paramsOf('instance.moveDisk')).toEqual([
      { instance, to: { kind: 'location', id: 't7' } },
    ]);
    expect(sheet.getByRole('list', { name: '搬移步驟' })).toBeVisible();
    unmount();
  });

  it('says what is missing when it does not fit, and cannot start', async () => {
    const small = { ...withT7, locations: [{ ...t7, availableBytes: 3 * GB }] };
    const { sheet, unmount } = await openSheet({ locations: small });
    expect(await sheet.findByText('空間不足：需要 11 GB，只剩 3 GB。')).toBeVisible();
    expect(sheet.getByRole('button', { name: '搬移' })).toBeDisabled();
    unmount();
  });

  it('asks for no room on the disk the sandbox is on already', async () => {
    const own = { ...t7, id: 'own', path: '/Users/me/Sandboxes/Claude Manager Linux' };
    const { sheet, user, paramsOf, unmount } = await openSheet({
      locations: { ...home, locations: [{ ...own, availableBytes: 3 * GB }] },
    });
    expect(await sheet.findByRole('radio', { name: /Sandboxes/ })).toBeChecked();
    expect(sheet.queryByText(/11 GB/)).toBeNull();
    await user.click(sheet.getByRole('button', { name: '搬移' }));
    expect(paramsOf('instance.moveDisk')).toEqual([
      { instance, to: { kind: 'location', id: 'own' } },
    ]);
    unmount();
  });

  it('lists a place that is not connected without letting it be chosen', async () => {
    const gone = {
      ...t7,
      availableBytes: undefined,
      missing: { path: T7, cause: 'notConnected' as const, since: '2026-01-02T03:04:05Z' },
    };
    const { sheet, unmount } = await openSheet({ locations: { ...home, locations: [gone] } });
    const place = await sheet.findByRole('radio', { name: /T7/ });
    expect(place).toBeDisabled();
    expect(place).not.toBeChecked();
    expect(sheet.getByText('磁碟未連接')).toBeVisible();
    expect(sheet.getByRole('button', { name: '搬移' })).toBeDisabled();
    unmount();
  });

  it('takes a folder the person picks, with what to know about its disk', async () => {
    const { sheet, user, connection, paramsOf, unmount } = await openSheet({
      locations: home,
      check: () => ({ ...T7_CHECK, isEncrypted: false }),
    });
    connection.host.pickFolder = async () => '/Volumes/T7';
    expect(sheet.queryByRole('radiogroup')).toBeNull();
    expect(sheet.getByRole('button', { name: '搬移' })).toBeDisabled();
    await user.click(sheet.getByRole('button', { name: '選擇資料夾…' }));
    expect(await sheet.findByRole('radio', { name: /T7/ })).toBeChecked();
    expect(sheet.getByText('拔掉這個磁碟時，放在上面的帳號無法啟動。')).toBeVisible();
    expect(
      sheet.getByText('這個磁碟沒有加密，拿到它的人能讀取、也能修改沙箱裡的內容。'),
    ).toBeVisible();
    await user.click(sheet.getByRole('button', { name: '搬移' }));
    expect(paramsOf('instance.moveDisk')).toEqual([
      { instance, to: { kind: 'folder', path: '/Volumes/T7' } },
    ]);
    unmount();
  });

  it('says why a folder cannot be used and keeps the rest of the choice', async () => {
    const { sheet, user, connection, unmount } = await openSheet({
      check: () => ({
        code: 'disk_location_unusable',
        message: 'network volume',
        params: { path: '/Volumes/Share', reason: 'network' },
      }),
    });
    connection.host.pickFolder = async () => '/Volumes/Share';
    await sheet.findByRole('radio', { name: /新帳號的沙箱位置/ });
    await user.click(sheet.getByRole('button', { name: '選擇資料夾…' }));
    expect(await sheet.findByText('不能放在網路位置。')).toBeVisible();
    expect(sheet.getByRole('radio', { name: /新帳號的沙箱位置/ })).toBeChecked();
    unmount();
  });

  it('does not offer this computer’s folders for a linked one', async () => {
    const { sheet, unmount } = await openSheet({}, true);
    expect(await sheet.findByRole('radio', { name: /新帳號的沙箱位置/ })).toBeChecked();
    expect(sheet.queryByRole('button', { name: '選擇資料夾…' })).toBeNull();
    unmount();
  });

  it('waits for the account to stop', async () => {
    const { sheet, unmount } = await openSheet({
      accounts: [{ ...work, status: { ...work.status, state: { kind: 'running' } } }],
    });
    expect(await sheet.findByText('先停止帳號並關閉工作階段')).toBeVisible();
    expect(sheet.getByRole('button', { name: '搬移' })).toBeDisabled();
    unmount();
  });

  it('shows why the daemon would not start, in the form', async () => {
    const { sheet, user, unmount } = await openSheet({ refused: { [instance]: broken } });
    await sheet.findByRole('radio', { name: /新帳號的沙箱位置/ });
    await user.click(sheet.getByRole('button', { name: '搬移' }));
    expect(await sheet.findByText(/副本和原來的不一致/)).toBeVisible();
    expect(sheet.getByRole('button', { name: '搬移' })).toBeEnabled();
    unmount();
  });

  it('says what to do about the disk of the last move while that does not answer', async () => {
    const refused: ApiError = {
      code: 'disk_move_in_progress',
      message: 'the account’s Linux disk is being moved',
      params: { account: 'Work' },
    };
    const { sheet, user, unmount } = await openSheet({ refused: { [instance]: refused } });
    await sheet.findByRole('radio', { name: /新帳號的沙箱位置/ });
    await user.click(sheet.getByRole('button', { name: '搬移' }));
    expect(await sheet.findByText(/那個磁碟還沒有回應：把它接好或拔掉後再試一次。/)).toBeVisible();
    unmount();
  });

  it('names what was in the way under the details', async () => {
    const detail = `${T7}/0190a5b2 is in the way`;
    const failed = { ...broken, params: { ...broken.params, reason: 'copy', detail } };
    const { sheet, user, unmount } = await openSheet({ refused: { [instance]: failed } });
    await sheet.findByRole('radio', { name: /新帳號的沙箱位置/ });
    await user.click(sheet.getByRole('button', { name: '搬移' }));
    expect(await sheet.findByText(/如果還是不行，就換一個位置。/)).toBeVisible();
    await user.click(sheet.getByRole('button', { name: '詳細資訊' }));
    expect(sheet.getByText(detail)).toBeVisible();
    unmount();
  });
});

describe('following a move', () => {
  it('shows the step that runs, its bytes, and lets it be called off', async () => {
    const { sheet, user, feed, ended, paramsOf, unmount } = await openSheet({
      accounts: [{ ...work, status: { ...work.status, state: copying } }],
    });
    feed.send({
      event: 'instance.moveDisk.progress',
      data: { instance, stage: 'copying', done: 3 * GB, total: 10 * GB },
    });
    expect(await sheet.findByText('3 GB / 10 GB')).toBeVisible();
    expect(sheet.getAllByRole('listitem').map((step) => step.textContent)).toHaveLength(5);
    await user.click(sheet.getByRole('button', { name: '取消搬移' }));
    expect(paramsOf('instance.moveDisk.cancel')).toEqual([{ instance }]);
    ended({ kind: 'cancelled' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(await screen.findByText('已取消搬移，「Work」還在原位置')).toBeVisible();
    unmount();
  });

  it('cannot be called off once the account has changed places', async () => {
    const { sheet, unmount } = await openSheet({
      accounts: [
        { ...work, status: { ...work.status, state: { ...copying, stage: 'confirming' } } },
      ],
    });
    expect(sheet.queryByRole('button', { name: '取消搬移' })).toBeNull();
    expect(sheet.getByRole('button', { name: '在背景繼續' })).toHaveFocus();
    unmount();
  });

  it('says what a queued move waits for', async () => {
    const { sheet, unmount } = await openSheet({
      accounts: [{ ...work, status: { ...work.status, state: { ...copying, stage: 'waiting' } } }],
    });
    expect(sheet.getByText('排隊中，前面的帳號搬完就開始')).toBeVisible();
    unmount();
  });

  it('goes on closed, and is where it was when opened again', async () => {
    const { sheet, user, unmount } = await openSheet({
      accounts: [{ ...work, status: { ...work.status, state: copying } }],
    });
    await user.click(sheet.getByRole('button', { name: '在背景繼續' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await user.click(screen.getByRole('button', { name: 'open again' }));
    expect(await screen.findByRole('list', { name: '搬移步驟' })).toBeVisible();
    unmount();
  });

  it.each(['state first', 'end first'] as const)('closes when it is done, %s', async (order) => {
    const { feed, ended, unmount } = await openSheet({
      accounts: [{ ...work, status: { ...work.status, state: copying } }],
    });
    const steps = [
      () => feed.status(work, { state: { kind: 'stopped' } }),
      () => ended({ kind: 'moved', freed: 10 * GB }),
    ];
    for (const step of order === 'state first' ? steps : steps.reverse()) step();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(
      await screen.findByText('「Work」已搬到 /Volumes/T7/Claude Manager Linux'),
    ).toBeVisible();
    expect(screen.getByText('「這台 Mac」空出 10 GB')).toBeVisible();
    unmount();
  });

  it.each(['state first', 'end first'] as const)(
    'comes back to the form with the reason when it fails, %s',
    async (order) => {
      const { sheet, feed, ended, unmount } = await openSheet({
        accounts: [{ ...work, status: { ...work.status, state: copying } }],
      });
      const steps = [
        () => feed.status(work, { state: { kind: 'stopped' } }),
        () => ended({ kind: 'failed', error: broken }),
      ];
      for (const step of order === 'state first' ? steps : steps.reverse()) step();
      expect(await sheet.findByText(/副本和原來的不一致/)).toBeVisible();
      expect(sheet.getByRole('button', { name: '搬移' })).toBeEnabled();
      // The sheet says it, so no toast says it again.
      expect(screen.queryByRole('button', { name: '再搬一次' })).toBeNull();
      unmount();
    },
  );
});

describe('an account that would not start at its new place', () => {
  const error: ApiError = { code: 'vm_start_failed', message: 'no start' };
  const oldDisk = { path: home.default.path, bytes: 10 * GB, canGoBack: true };

  async function failToStart(stub: Partial<DiskStub> = {}) {
    const opened = await openSheet({
      accounts: [{ ...work, status: { ...work.status, state: copying } }],
      ...stub,
    });
    opened.feed.status(work, { state: { kind: 'stopped' }, oldDisk });
    opened.ended({ kind: 'startFailed', error });
    await opened.sheet.findByText('「Work」在新位置沒能啟動');
    return opened;
  }

  it('goes back when asked', async () => {
    const { sheet, user, paramsOf, unmount } = await failToStart();
    expect(sheet.getByText('原來的檔案還在，可以搬回去。')).toBeVisible();
    await user.click(sheet.getByRole('button', { name: '搬回原位置' }));
    expect(paramsOf('instance.moveDisk.back')).toEqual([{ instance }]);
    expect(await screen.findByText('「Work」已搬回原位置')).toBeVisible();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    unmount();
  });

  it.each(['state first', 'answer first'] as const)(
    'says why it could not go back, %s',
    async (order) => {
      let refuse = (_: unknown) => {};
      const back = () => new Promise<void>((_, reject) => (refuse = reject));
      const { sheet, user, feed, unmount } = await failToStart({ back });
      await user.click(sheet.getByRole('button', { name: '搬回原位置' }));
      const stages: DiskMoveStage[] = ['switching'];
      feed.status(work, {
        state: { kind: 'moving', to: home.default.path, stage: 'switching', stages },
        oldDisk,
      });
      expect(await sheet.findByRole('list', { name: '搬移步驟' })).toBeVisible();
      const reason: ApiError = {
        code: 'disk_missing',
        message: 'away',
        params: { account: 'claude1', path: T7, reason: 'not_connected' },
      };
      const steps = [
        () => feed.status(work, { state: { kind: 'stopped' }, oldDisk }),
        () => act(async () => refuse(new DaemonError(reason))),
      ];
      for (const step of order === 'state first' ? steps : steps.reverse()) await step();
      expect(await sheet.findByText('磁碟「T7」未連接')).toBeVisible();
      expect(sheet.getByRole('button', { name: '搬回原位置' })).toBeEnabled();
      unmount();
    },
  );

  it('stays without asking the daemon anything', async () => {
    const { sheet, user, asked, unmount } = await failToStart();
    const before = asked.length;
    await user.click(sheet.getByRole('button', { name: '保留新位置' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(asked).toHaveLength(before);
    unmount();
  });

  it('offers the same two ways when opened later', async () => {
    const { sheet, unmount } = await openSheet({
      accounts: [{ ...work, status: { ...work.status, oldDisk } }],
    });
    expect(sheet.getByText('「Work」還沒在新位置啟動過')).toBeVisible();
    expect(sheet.getByRole('button', { name: '搬回原位置' })).toBeEnabled();
    expect(sheet.queryByRole('radiogroup')).toBeNull();
    unmount();
  });
});
