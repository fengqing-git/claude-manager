import { act, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { expect, it, vi } from 'vitest';
import { type DialogsContextValue, useDialogs } from '@/app/dialogs';
import { createMockConnection } from '@/ipc/mock';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useFolderPick } from './useFolderPick';

let dialogs: DialogsContextValue;

function Pick() {
  dialogs = useDialogs();
  const pick = useFolderPick(sampleInstance('research'));
  const [isPicking, setPicking] = useState(false);
  const choose = async () => {
    setPicking(true);
    await pick();
    setPicking(false);
  };
  return (
    <button type="button" disabled={isPicking} onClick={() => void choose()}>
      choose
    </button>
  );
}

it('is over when another dialog takes the place of the one that asks how to share', async () => {
  const connection = createMockConnection({ live: false, latency: 0 });
  vi.spyOn(connection.host, 'pickFolder').mockResolvedValue('/Users/me/Developer/app/packages/web');
  const { user, unmount } = renderWithProviders(<Pick />, { connection });
  const button = await screen.findByRole('button', { name: 'choose' });
  await user.click(button);
  await screen.findByRole('dialog', { name: '共用資料夾' });
  expect(button).toBeDisabled();
  act(() => dialogs.open({ kind: 'moveToApplications' }));
  await waitFor(() => expect(button).toBeEnabled());
  unmount();
});
