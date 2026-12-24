// 駕駛員's box while an input method has letters in it: whatever comes back to the box meanwhile
// waits until the word is chosen, and neither is lost.
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { forgetDraft, readDraft, restoreDraft } from '@/features/claudeChat/draft/draftStore';
import { apiError, DaemonError } from '@/ipc/errors';
import { goalIds } from '@/ipc/mock/crew';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from '../CrewPage';
import { crewMock, findLead } from '../crewTestKit';
import { clearSaid } from './outbox';
import { leadChatKey } from './watchedChat';

const KEY = leadChatKey(goalIds.signIn);

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  toastQueue.clear();
  clearSaid(goalIds.signIn);
  forgetDraft(KEY);
  dispose?.();
  dispose = null;
});

async function open() {
  const { connection } = crewMock();
  dispose = connection.dispose;
  const { user } = renderWithProviders(<CrewPage />, {
    path: `/team?goal=${goalIds.signIn}`,
    route: '/team',
    connection,
  });
  const lead = await findLead();
  const box = (await within(lead).findByRole('textbox', {
    name: /^跟駕駛員說話/,
  })) as HTMLTextAreaElement;
  /** The input method leaves `value` in the box, the caret at `at`. */
  const writes = (value: string, at = value.length) =>
    fireEvent.change(box, { target: { value, selectionStart: at, selectionEnd: at } });
  return { user, client: connection.client, lead, box, writes };
}

/** A message is back in the box, as after Stop, or once it is taken back. */
function comesBack(text: string) {
  act(() => {
    restoreDraft(KEY, { text, images: [], files: [] });
  });
}

describe('駕駛員’s box, while an input method writes in it', () => {
  it('takes in a message that was refused only once the word is chosen, and keeps both', async () => {
    const { user, client, box, writes } = await open();
    const call = client.call.bind(client);
    let refuse: (error: unknown) => void = () => {};
    vi.spyOn(client, 'call').mockImplementation(((method: 'crew.goals', params: never) =>
      (method as string) === 'crew.sendGoal'
        ? new Promise((_resolve, reject) => {
            refuse = reject;
          })
        : call(method, params)) as typeof client.call);
    await user.type(box, '先修登入{Enter}');
    expect(box).toHaveValue('');
    fireEvent.compositionStart(box);
    writes('ni');
    await act(async () => refuse(new DaemonError(apiError('internal', 'no answer'))));
    await waitFor(() => expect(readDraft(KEY).text).toBe('先修登入\nni'));
    expect(box).toHaveValue('ni');
    writes('ni hao');
    expect(box).toHaveValue('ni hao');
    // WebKit takes the letters away before it puts the word in their place.
    writes('');
    writes('你好');
    fireEvent.compositionEnd(box);
    expect(box).toHaveValue('先修登入\n你好');
    expect(readDraft(KEY).text).toBe('先修登入\n你好');
  });

  it('keeps the caret behind a word chosen between others', async () => {
    const { box, writes } = await open();
    writes('a  b');
    fireEvent.compositionStart(box);
    writes('a ni b', 4);
    comesBack('先修登入');
    expect(box).toHaveValue('a ni b');
    expect([box.selectionStart, box.selectionEnd]).toEqual([4, 4]);
    writes('a 你 b', 3);
    fireEvent.compositionEnd(box);
    expect(box).toHaveValue('先修登入\na 你 b');
    const behind = '先修登入\na 你'.length;
    expect([box.selectionStart, box.selectionEnd]).toEqual([behind, behind]);
  });

  it('sends what came back along, though the box does not show it yet', async () => {
    const { user, client, lead, box, writes } = await open();
    const call = vi.spyOn(client, 'call');
    fireEvent.compositionStart(box);
    writes('ni');
    comesBack('先修登入');
    await user.click(within(lead).getByRole('button', { name: '傳送' }));
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith(
        'crew.sendGoal',
        expect.objectContaining({ text: '先修登入\nni' }),
      ),
    );
    expect(box).toHaveValue('');
  });

  it('still lists the members for an @ once the word around it is chosen', async () => {
    const { box, writes } = await open();
    fireEvent.compositionStart(box);
    writes('@');
    expect(screen.queryByRole('listbox')).toBeNull();
    fireEvent.compositionEnd(box);
    expect(await screen.findByRole('option', { name: /前端/ })).toBeInTheDocument();
  });
});
