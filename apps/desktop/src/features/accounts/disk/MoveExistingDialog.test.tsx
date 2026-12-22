import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError } from '@/ipc/errors';
import type { DiskLocations, DiskPlaceView, InstanceView } from '@/ipc/types';
import { type DiskStub, idleAccount, sampleDiskLocations, stubDisks } from '@/test/disks';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { accountsElsewhere, MoveExistingDialog } from './MoveExistingDialog';

const GB = 1_000_000_000;

const T7: DiskPlaceView = {
  id: 't7',
  path: '/Volumes/T7/Claude Manager Linux',
  availableBytes: 410 * GB,
  accounts: [],
};

/** New accounts go to 「T7」, and `accounts` are still in the data folder. */
function toT7(accounts: InstanceView[], t7: Partial<DiskPlaceView> = {}): DiskLocations {
  return { ...sampleDiskLocations(accounts), locations: [{ ...T7, ...t7 }], newAccounts: 't7' };
}

async function show(accounts: InstanceView[], stub: Partial<DiskStub> = {}) {
  const disks = stubDisks({ locations: toT7(accounts), accounts, ...stub });
  const onOpenChange = vi.fn();
  const view = renderWithProviders(<MoveExistingDialog isOpen onOpenChange={onOpenChange} />, {
    connection: disks.connection,
  });
  const dialog = await screen.findByRole('dialog', { name: '要把現有帳號也搬過去嗎？' });
  const list = within(dialog).getByRole('list', { name: '要搬移的帳號' });
  return {
    ...view,
    onOpenChange,
    moves: () => disks.paramsOf('instance.moveDisk'),
    dialog: within(dialog),
    rows: within(list),
    row: (name: string) => {
      const row = within(list).getByRole('checkbox', { name }).closest('li');
      if (!row) throw new Error(`no row for ${name}`);
      return row;
    },
  };
}

afterEach(() => toastQueue.clear());

describe('moving the accounts there already', () => {
  it('lets the stopped ones be chosen, and says why the others can’t be', async () => {
    const accounts = [
      sampleInstance('work'),
      sampleInstance('clientA'),
      idleAccount('personal'),
      idleAccount('research'),
    ];
    const { dialog, rows, row, unmount } = await show(accounts);
    expect(rows.getAllByRole('checkbox')).toHaveLength(4);
    for (const view of [accounts[0], accounts[1]]) {
      const name = view?.instance.name ?? '';
      expect(rows.getByRole('checkbox', { name })).toBeDisabled();
      expect(rows.getByRole('checkbox', { name })).not.toBeChecked();
      expect(row(name)).toHaveTextContent('先停止');
    }
    for (const view of [accounts[2], accounts[3]]) {
      const name = view?.instance.name ?? '';
      expect(rows.getByRole('checkbox', { name })).toBeChecked();
      expect(row(name)).not.toHaveTextContent('先停止');
      expect(row(name)).toHaveTextContent('10 GB');
    }
    expect(dialog.getByRole('button', { name: '搬移 2 個' })).toBeEnabled();
    expect(dialog.getByText('需要 22 GB · 「T7」剩 410 GB')).toBeVisible();
    unmount();
  });

  it('says what else keeps an account where it is', async () => {
    const moving = idleAccount('work');
    moving.status.state = {
      kind: 'moving',
      to: '/Volumes/T7/Claude Manager Linux',
      stage: 'copying',
      stages: ['copying', 'switching'],
    };
    const missing = idleAccount('personal');
    const accounts = [moving, missing, idleAccount('research')];
    const old: DiskPlaceView = {
      id: 'old',
      path: '/Volumes/Old/Claude Manager Linux',
      accounts: [{ instance: missing.instance.id }],
      missing: {
        path: '/Volumes/Old/Claude Manager Linux',
        cause: 'notConnected',
        since: '2026-12-01T10:00:00Z',
      },
    };
    const locations = toT7([moving, idleAccount('research')]);
    const { dialog, rows, row, unmount } = await show(accounts, {
      locations: { ...locations, locations: [...locations.locations, old] },
    });
    expect(row(moving.instance.name)).toHaveTextContent('正在搬移');
    expect(row(missing.instance.name)).toHaveTextContent('磁碟未連接');
    expect(rows.getByRole('checkbox', { name: moving.instance.name })).toBeDisabled();
    expect(rows.getByRole('checkbox', { name: missing.instance.name })).toBeDisabled();
    expect(dialog.getByRole('button', { name: '搬移 1 個' })).toBeEnabled();
    unmount();
  });

  it('queues the chosen ones in the order of the list, one request after another', async () => {
    const accounts = [idleAccount('work'), idleAccount('personal'), idleAccount('research')];
    const { user, dialog, rows, moves, onOpenChange, unmount } = await show(accounts);
    const first = rows.getByRole('checkbox', { name: accounts[0]?.instance.name });
    // Chosen again last, it still goes first.
    await user.click(first);
    await user.click(rows.getByRole('checkbox', { name: accounts[1]?.instance.name }));
    await user.click(first);
    await user.click(dialog.getByRole('button', { name: '搬移 2 個' }));

    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(await screen.findByText('開始搬移 2 個帳號')).toBeVisible();
    const to = { kind: 'location', id: 't7' };
    expect(moves()).toEqual([
      { instance: ids.work, to },
      { instance: ids.research, to },
    ]);
    unmount();
  });

  it('chooses all or none at once', async () => {
    const accounts = [idleAccount('work'), idleAccount('personal'), idleAccount('research')];
    const { user, dialog, rows, unmount } = await show(accounts);
    const all = dialog.getByRole('checkbox', { name: '全選' });
    expect(all).toBeChecked();
    await user.click(rows.getByRole('checkbox', { name: accounts[1]?.instance.name }));
    expect(all).toBePartiallyChecked();
    await user.click(all);
    expect(dialog.getByRole('button', { name: '搬移 3 個' })).toBeEnabled();
    await user.click(all);
    expect(dialog.getByRole('button', { name: '搬移' })).toBeDisabled();
    expect(dialog.getByText('T7 · 剩 410 GB')).toBeVisible();
    unmount();
  });

  it('waits for fewer accounts when the disk has no room for all', async () => {
    const accounts = [idleAccount('work'), idleAccount('research')];
    const { user, dialog, rows, unmount } = await show(accounts, {
      locations: toT7(accounts, { availableBytes: 15 * GB }),
    });
    expect(dialog.getByRole('button', { name: '搬移 2 個' })).toBeDisabled();
    const space = dialog.getByRole('status');
    expect(space).toHaveTextContent('需要 22 GB · 「T7」剩 15 GB');
    expect(space).toHaveAttribute('data-tone', 'danger');

    await user.click(rows.getByRole('checkbox', { name: accounts[0]?.instance.name }));
    expect(dialog.getByRole('button', { name: '搬移 1 個' })).toBeEnabled();
    expect(space).not.toHaveAttribute('data-tone');
    unmount();
  });

  it('asks for no room on the disk the accounts are on already', async () => {
    const accounts = [idleAccount('work'), idleAccount('research')];
    const { dialog, unmount } = await show(accounts, {
      locations: toT7(accounts, {
        path: '/Users/me/Sandboxes/Claude Manager Linux',
        availableBytes: 3 * GB,
      }),
    });
    expect(dialog.getByRole('button', { name: '搬移 2 個' })).toBeEnabled();
    expect(dialog.getByRole('status')).toHaveTextContent('這台 Mac · 剩 3 GB');
    unmount();
  });

  it('moves nothing for 以後再說, which has the focus', async () => {
    const { user, dialog, moves, onOpenChange, unmount } = await show([idleAccount('work')]);
    expect(dialog.getByRole('button', { name: '以後再說' })).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(moves()).toEqual([]);
    unmount();
  });

  it('goes on after an account that is refused, and counts only what was queued', async () => {
    const accounts = [idleAccount('work'), idleAccount('research')];
    const { user, dialog, moves, unmount } = await show(accounts, {
      refused: { [ids.work]: apiError('internal', 'the disk went away') },
    });
    await user.click(dialog.getByRole('button', { name: '搬移 2 個' }));
    expect(await screen.findByText('開始搬移 1 個帳號')).toBeVisible();
    await waitFor(() => expect(toastQueue.visibleToasts).toHaveLength(2));
    expect(moves()).toHaveLength(2);
    unmount();
  });
});

describe('which accounts are elsewhere', () => {
  const work = idleAccount('work');
  const research = idleAccount('research');

  it('leaves out those there already and those being deleted', () => {
    const locations = toT7([work], { accounts: [{ instance: ids.research }] });
    expect(accountsElsewhere(locations, [work, research]).map(({ view }) => view)).toEqual([work]);
    const deleting = { ...work, status: { ...work.status, state: { kind: 'deleting' as const } } };
    expect(accountsElsewhere(locations, [deleting, research])).toEqual([]);
  });

  it('counts from the data folder when new accounts go there again', () => {
    const { newAccounts: _t7, ...locations } = toT7([work], {
      accounts: [{ instance: ids.research }],
    });
    const found = accountsElsewhere(locations, [work, research]);
    expect(found.map(({ view }) => view)).toEqual([research]);
  });
});
