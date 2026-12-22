// Deleting a conversation that waits to go on in Claude Desktop.
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { dismissMove } from '@/features/continueInDesktop/moveFlow';
import { moveKey, moveOf, showMove } from '@/features/continueInDesktop/moves';
import type { DaemonClient } from '@/ipc/client';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import type { ApiError } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { DeleteConversationDialog } from './DeleteConversationDialog';

const SESSION = '0192f7a0-0006-7000-8001-000000000005';
const work = sampleInstance('work');
const move = () => moveOf(ids.work, SESSION);

/** The dialog, for a conversation at work in a terminal of the account. */
function dialog(answers: readonly (ApiError | null)[]) {
  const subject = { instance: ids.work, slot: 1, session: SESSION, title: '首頁載入速度' };
  showMove(subject, { kind: 'waiting', work: 'busy' });
  const connection = createMockConnection({ live: false, latency: 0 });
  const real = connection.client.call.bind(connection.client);
  const left = [...answers];
  /** Whether it still waited as each deletion was asked for. */
  const waited: boolean[] = [];
  vi.spyOn(connection.client, 'call').mockImplementation(((method, params) => {
    if (method !== 'conversations.delete') return real(method, params);
    waited.push(move() !== undefined);
    const refusal = left.shift();
    return refusal ? Promise.reject(refusal) : Promise.resolve({ removed: 1 });
  }) as DaemonClient['call']);
  const onOpenChange = vi.fn();
  const rendered = renderWithProviders(
    <DeleteConversationDialog
      view={work}
      tab={null}
      title={subject.title}
      session={SESSION}
      subSessions={0}
      onOpenChange={onOpenChange}
    />,
    { connection },
  );
  const press = async (name: string) => {
    const shown = await screen.findByRole('alertdialog');
    await rendered.user.click(within(shown).getByRole('button', { name }));
  };
  return { ...rendered, onOpenChange, press, waited };
}

afterEach(() => {
  dismissMove(moveKey(ids.work, SESSION));
  toastQueue.clear();
});

describe('a conversation that waits to go on in Claude Desktop', () => {
  it('waits no more once it is deleted', async () => {
    const { onOpenChange, press, unmount } = dialog([null]);
    await press('刪除');
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect(move()).toBeUndefined();
    unmount();
  });

  it('waits on when it is not, until its work is cut off for that', async () => {
    const { onOpenChange, press, waited, unmount } = dialog([
      apiError('conversation_in_use', 'the conversation is open', { place: 'linux' }),
      null,
    ]);
    await press('刪除');
    await screen.findByRole('button', { name: '結束並刪除' });
    expect(move()?.step.kind).toBe('waiting');
    await press('結束並刪除');
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect(waited).toEqual([true, false]);
    unmount();
  });
});
