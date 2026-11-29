import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { FoldersSection } from './FoldersSection';

describe('FoldersSection', () => {
  it('lets the account change a folder it only read, and only where it has access', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const papers = (await connection.client.call('folder.list', null)).find((folder) =>
      folder.path.endsWith('/papers'),
    );
    if (!papers) throw new Error('no papers folder');
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(
      <FoldersSection view={sampleInstance('work')} />,
      { connection },
    );

    const mode = await screen.findByRole('button', { name: /「papers」的權限/ });
    expect(mode).toHaveTextContent('只能讀取');
    expect(screen.getByRole('button', { name: /「app」的權限/ })).toHaveTextContent('可以修改');
    // Work doesn't see "notes", so there is nothing to choose there.
    expect(screen.getByRole('checkbox', { name: /notes/ })).not.toBeChecked();
    expect(screen.queryByRole('button', { name: /「notes」的權限/ })).toBeNull();

    await user.click(mode);
    await user.click(await screen.findByRole('option', { name: '可以修改' }));
    expect(mode).toHaveTextContent('可以修改');
    expect(call).toHaveBeenCalledWith('folder.setReadOnly', {
      id: papers.id,
      instance: ids.work,
      readOnly: false,
    });
    await waitFor(async () => {
      const folders = await connection.client.call('folder.list', null);
      expect(folders.find((folder) => folder.id === papers.id)?.readOnly).toEqual([]);
    });
    unmount();
  });
});
