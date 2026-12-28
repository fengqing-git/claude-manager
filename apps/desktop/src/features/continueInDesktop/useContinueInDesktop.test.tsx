import { screen, waitFor } from '@testing-library/react';
import { afterEach, expect, it } from 'vitest';
import { shellWith } from '@/features/accounts/startChoice/startChoiceTestKit';
import {
  EDIT_PROXY,
  NOT_READ,
  notStored,
  toWhatIsMissing,
} from '@/features/errors/proxyFixTestKit';
import { DaemonError } from '@/ipc/errors';
import type { ApiError } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { dismissMove } from './moveFlow';
import { moveKey } from './moves';
import { refusal, resetMoves, SESSION } from './moveTestKit';
import { useContinueInDesktop } from './useContinueInDesktop';

const research = sampleInstance('research');

/** As from the overview or another account's page, where no strip of this one shows. */
function Elsewhere() {
  const { start } = useContinueInDesktop(research);
  return (
    <button type="button" onClick={() => start(SESSION, '首頁載入速度')}>
      在桌面版繼續
    </button>
  );
}

afterEach(() => {
  dismissMove(moveKey(ids.research, SESSION));
  resetMoves();
  toastQueue.clear();
});

/** Claude Desktop has the account started first, which ends with `error`. */
async function fails(error: ApiError) {
  const { bridge, connection, send } = shellWith();
  const answer = connection.client.call.bind(connection.client);
  connection.client.call = ((method, params) =>
    method === 'conversations.continueInDesktop'
      ? Promise.reject(new DaemonError(refusal.accountStopped))
      : answer(method, params)) as typeof connection.client.call;
  const view = renderWithProviders(<Elsewhere />, { connection });
  await view.user.click(await screen.findByRole('button', { name: '在桌面版繼續' }));
  await waitFor(() => expect(bridge.open).toHaveBeenCalled());
  await send({ instance: ids.research, phase: 'failed', error });
  expect(await screen.findByText('桌面版沒能開啟，這段對話還在這裡')).toBeInTheDocument();
  return view;
}

it('leads to the account’s proxy where nothing is stored for it', async () => {
  const { user, unmount } = await fails(notStored('Taipei'));
  await toWhatIsMissing(user, screen.getByRole('button', { name: EDIT_PROXY }));
  unmount();
});

it('has no such button where that only could not be read', async () => {
  const { unmount } = await fails(NOT_READ);
  expect(screen.queryByRole('button', { name: EDIT_PROXY })).toBeNull();
  unmount();
});
