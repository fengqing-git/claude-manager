import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { FolderView } from '@/ipc/types';
import { ids, sampleSnapshot } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ListGroup } from '@/ui/List';
import { FolderRow } from './FolderRow';
import { FolderSheet } from './FolderSheet';

/** The sample "app" folder, which Work and Personal see, as collaboration left it. */
function collaborated(): {
  folder: FolderView;
  accounts: ReturnType<typeof sampleSnapshot>['instances'];
} {
  const snapshot = sampleSnapshot();
  const app = snapshot.folders.find((folder) => folder.path.endsWith('/app'));
  if (!app) throw new Error('no sample app folder');
  const folder: FolderView = {
    ...app,
    instances: [ids.work, ids.personal, ids.research],
    readOnly: [],
    sharedForTasks: [
      {
        instance: ids.research,
        change: 'shared',
        leader: ids.work,
        job: 'tabc1',
        label: '登入頁',
        at: '2026-11-23T11:40:00Z',
      },
      {
        instance: ids.personal,
        change: 'madeWritable',
        leader: ids.work,
        job: 'tdef2',
        label: '',
        at: '2026-11-23T11:41:00Z',
      },
    ],
  };
  return { folder, accounts: snapshot.instances };
}

describe('folders that collaboration changed', () => {
  it('say in the folder’s settings which task shared it or let an account change it', async () => {
    const { folder, accounts } = collaborated();
    const connection = createMockConnection({ live: false, latency: 0 });
    const { unmount } = renderWithProviders(
      <FolderSheet
        isOpen
        onOpenChange={() => {}}
        folder={folder}
        accounts={accounts}
        onStopSharing={() => {}}
      />,
      { connection },
    );
    const sheet = await screen.findByRole('dialog', { name: 'app' });
    expect(within(sheet).getByText('協作時自動共用（Work 的「登入頁」）')).toBeVisible();
    // A share from before titles were kept names no task number.
    expect(within(sheet).getByText('協作時改成可以修改（Work 派的任務）')).toBeVisible();
    expect(within(sheet).getAllByText(/協作時/)).toHaveLength(2);
    unmount();
  });

  it('name the accounts in the folder list, and only while they keep their access', async () => {
    const { folder, accounts } = collaborated();
    const showRow = (shown: FolderView) =>
      renderWithProviders(
        <ListGroup>
          <FolderRow
            folder={shown}
            accounts={accounts}
            onOpen={() => {}}
            onStopSharing={() => {}}
          />
        </ListGroup>,
        { connection: createMockConnection({ live: false, latency: 0 }) },
      );
    const first = showRow(folder);
    expect(await screen.findByText('Personal、Research 的權限由協作自動加上')).toBeVisible();
    first.unmount();

    const second = showRow({ ...folder, instances: [ids.work, ids.personal] });
    expect(await screen.findByText('Personal 的權限由協作自動加上')).toBeVisible();
    second.unmount();
  });
});
