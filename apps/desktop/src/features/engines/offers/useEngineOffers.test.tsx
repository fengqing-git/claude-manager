import { act, screen, waitFor, within } from '@testing-library/react';
import type { UserEvent } from '@testing-library/user-event';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { EDIT_PROXY, notStored, toWhatIsMissing } from '@/features/errors/proxyFixTestKit';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { apiError, DaemonError } from '@/ipc/errors';
import { applyEvent } from '@/ipc/events';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import type { MockEngineCase } from '@/ipc/mock/engines';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import { queryKeys } from '@/ipc/queryKeys';
import type { EngineAuthorization } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { Sheet } from '@/ui/Sheet';
import { showToast, toastQueue } from '@/ui/Toast';
import { useAuthorizations } from '../authorizations';
import { useAskInPlace, useSignInPlace } from './inPlace';
import { useEngineOffers } from './useEngineOffers';

const NAMED = 'Claude 桌面版登入了 studio@example.com';
const UNNAMED = '你剛登入了 Claude 桌面版';
const about = (name: string) => `在 Anthropic 的授權頁同意一次，${name} 的對話也能用這個帳號。`;
const SHEET = '授權桌面版的帳號';
const DONE = 'Personal 的對話可以用 studio@example.com 了。';
const DESKTOP = { instance: ids.personal, engine: 'desktop' } as const;
/** Longer than the breath before a question. */
const A_WHILE = 800;
/** Such breaths add up, as does the moment a sheet takes to say that it went well. */
const PATIENT = { timeout: 15_000 };

/**
 * The main window: somewhere to write, a conversation that can ask about Personal itself and then
 * shows how its sign-in goes, and a dialog about something else.
 */
function MainWindow() {
  const [isAsking, setAsking] = useState(false);
  const [isOpen, setOpen] = useState(false);
  const signsIn = useAuthorizations().some(
    ({ instance, state }) => instance === ids.personal && state.kind !== 'done',
  );
  useAskInPlace(ids.personal, isAsking);
  useSignInPlace(ids.personal, isAsking && signsIn);
  useEngineOffers();
  return (
    <>
      <input aria-label="訊息" />
      <button type="button" onClick={() => setAsking((is) => !is)}>
        對話
      </button>
      <button type="button" onClick={() => setOpen(true)}>
        別的事
      </button>
      <Sheet isOpen={isOpen} onOpenChange={setOpen} title="別的事">
        <p>還沒做完。</p>
      </Sheet>
    </>
  );
}

let dispose = () => {};
afterEach(() => {
  dispose();
  dispose = () => {};
  toastQueue.clear();
});

async function open(...cases: [slot: number, which: MockEngineCase][]) {
  const connection = createMockConnection({ live: false, latency: 0 });
  for (const [slot, which] of cases) connection.scenarios.engines(slot, which);
  /** What the background service answers with an error. */
  const refused = new Set<MethodName>();
  const answer = connection.client.call.bind(connection.client);
  const call = vi
    .spyOn(connection.client, 'call')
    .mockImplementation(((method, params) =>
      refused.has(method)
        ? Promise.reject(new DaemonError(apiError('internal', 'no')))
        : answer(method, params)) as typeof connection.client.call);
  const sent = (method: MethodName) =>
    call.mock.calls.filter(([each]) => each === method).map(([, params]) => params);
  const view = renderWithProviders(<MainWindow />, { connection });
  dispose = view.unmount;
  await screen.findByRole('textbox', { name: '訊息' });
  return { ...view, refused, sent };
}

type View = Awaited<ReturnType<typeof open>>;

async function findToast(words: string): Promise<HTMLElement> {
  const text = await screen.findByText(words, undefined, { timeout: 4000 });
  const toast = text.closest<HTMLElement>('[role="alertdialog"]');
  if (!toast) throw new Error(`no toast says ${words}`);
  return toast;
}

const wait = (milliseconds: number) =>
  act(async () => {
    await new Promise((resolve) => setTimeout(resolve, milliseconds));
  });

/** Presses 「授權」 on the question that says `words`; the sheet it opens. */
async function authorize(user: UserEvent, words = NAMED, title = SHEET): Promise<HTMLElement> {
  await user.click(within(await findToast(words)).getByRole('button', { name: '授權' }));
  return screen.findByRole('dialog', { name: title });
}

const close = (user: UserEvent, sheet: HTMLElement) =>
  user.click(within(sheet).getByRole('button', { name: '關閉' }));

const agree = async (user: UserEvent) =>
  user.type(await screen.findByRole('textbox', { name: '驗證碼' }), 'code{Enter}');

/** Somebody agrees on the page with no sheet there, as from the account's settings. */
async function agreeElsewhere({ connection, queryClient }: View): Promise<void> {
  const { id } = await waitFor(() => {
    const waiting = queryClient
      .getQueryData<EngineAuthorization[]>(queryKeys.authorizations)
      ?.find(({ state }) => state.kind === 'waiting');
    if (!waiting) throw new Error('nothing waits for a code');
    return waiting;
  });
  await act(async () => {
    await connection.client.call('engine.submitCode', { id, code: 'code' });
  });
}

/** How the first authorization stands. */
const standing = ({ queryClient }: View) =>
  queryClient.getQueryData<EngineAuthorization[]>(queryKeys.authorizations)?.[0]?.state.kind;

const inFront = (is: boolean) => vi.spyOn(document, 'hasFocus').mockReturnValue(is);

describe('somebody signed in to Claude Desktop', PATIENT, () => {
  it('is asked about by name, with two answers and nothing else to press', async () => {
    await open([2, 'offerDesktopOnly']);
    const toast = within(await findToast(NAMED));
    expect(toast.getByText(about('Personal'))).toBeVisible();
    expect(toast.getAllByRole('button').map((button) => button.textContent)).toEqual([
      '以後再說',
      '授權',
    ]);
  });

  it.each(['offerUnnamed', 'offerReturned'] as const)(
    'names nobody while only the official page knows who it is (%s)',
    async (which) => {
      await open([2, which]);
      const toast = await findToast(UNNAMED);
      expect(
        within(toast).getByText(
          '想讓 Personal 的對話用同一個帳號，在 Anthropic 的授權頁確認帳號並同意。',
        ),
      ).toBeVisible();
      expect(toast).not.toHaveTextContent('@');
    },
  );

  it('is not asked about in a window that shows another computer', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.engines(2, 'offerDesktopOnly');
    const view = renderWithProviders(
      <LinkedWindowProvider value={mockLinkedWindow('Ada')}>
        <MainWindow />
      </LinkedWindowProvider>,
      { connection },
    );
    dispose = view.unmount;
    await waitFor(() =>
      expect(view.queryClient.getQueryData(queryKeys.engineOffers)).toHaveLength(1),
    );
    await wait(A_WHILE);
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });

  it('takes the focus from nobody', async () => {
    const { connection, user } = await open();
    const box = screen.getByRole('textbox', { name: '訊息' });
    await user.type(box, '你');
    act(() => connection.scenarios.engines(2, 'offerDesktopOnly'));
    await findToast(NAMED);
    expect(box).toHaveFocus();
    await user.keyboard('好');
    expect(box).toHaveValue('你好');
  });

  it('is put off for good, by the name that was asked about', async () => {
    const { sent, user } = await open([2, 'offerDesktopOnly']);
    await user.click(within(await findToast(NAMED)).getByRole('button', { name: '以後再說' }));
    expect(sent('engine.declineOffer')).toEqual([
      { instance: ids.personal, email: 'studio@example.com' },
    ]);
    await wait(A_WHILE);
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });

  it('is put off without a name while nobody knows it', async () => {
    const { sent, user } = await open([2, 'offerUnnamed']);
    await user.click(within(await findToast(UNNAMED)).getByRole('button', { name: '以後再說' }));
    expect(sent('engine.declineOffer')).toEqual([{ instance: ids.personal }]);
  });

  it('is asked about again when the answer did not get through', async () => {
    const { refused, user } = await open([2, 'offerDesktopOnly']);
    refused.add('engine.declineOffer');
    await user.click(within(await findToast(NAMED)).getByRole('button', { name: '以後再說' }));
    await findToast('發生了未預期的問題');
    await findToast(NAMED);
  });

  it('is named where the question stands, once the name is known', async () => {
    const { connection, sent, user } = await open([2, 'offerUnnamed']);
    const toast = await findToast(UNNAMED);
    const [question] = toastQueue.visibleToasts;
    act(() => connection.scenarios.engines(2, 'offerDesktopOnly'));
    expect(await within(toast).findByText(NAMED)).toBeVisible();
    await wait(A_WHILE);
    expect(toastQueue.visibleToasts).toEqual([question]);
    await user.click(within(toast).getByRole('button', { name: '以後再說' }));
    expect(sent('engine.declineOffer')).toEqual([
      { instance: ids.personal, email: 'studio@example.com' },
    ]);
  });

  it('is asked about no more once there is nothing to ask', async () => {
    const { connection } = await open([2, 'offerDesktopOnly']);
    await findToast(NAMED);
    act(() => connection.scenarios.engines(2, 'desktopReady'));
    await waitFor(() => expect(screen.queryByText(NAMED)).toBeNull());
  });

  it('is asked about no more once the account is authorized elsewhere', async () => {
    const { connection } = await open([2, 'offerReturned']);
    await findToast(UNNAMED);
    await act(async () => {
      await connection.client.call('engine.authorize', DESKTOP);
    });
    await waitFor(() => expect(screen.queryByText(UNNAMED)).toBeNull());
  });

  it('waits its turn: one account at a time, who has waited longest first', async () => {
    const { connection, user } = await open([2, 'offerDesktopOnly']);
    const toast = await findToast(about('Personal'));
    const [question] = toastQueue.visibleToasts;
    act(() => {
      connection.scenarios.engines(1, 'offerDesktopOnly');
      connection.scenarios.engines(4, 'offerDesktopOnly');
    });
    await wait(A_WHILE);
    expect(toastQueue.visibleToasts).toEqual([question]);
    // Whatever else there is to say still has room.
    act(() => void showToast({ title: '已複製' }));
    expect(await screen.findByText('已複製')).toBeVisible();

    await user.click(within(toast).getByRole('button', { name: '以後再說' }));
    await findToast(about('Work'));
    expect(screen.queryByText(about('Research'))).toBeNull();
    // The next comes just as well when a question ends by itself.
    act(() => connection.scenarios.engines(1, 'desktopReady'));
    await findToast(about('Research'));
    expect(screen.queryByText(about('Work'))).toBeNull();
  });

  it('is left to a conversation on screen that asks the same', async () => {
    const { user } = await open([2, 'offerDesktopOnly']);
    await findToast(NAMED);
    await user.click(screen.getByRole('button', { name: '對話' }));
    await waitFor(() => expect(screen.queryByText(NAMED)).toBeNull());
    await wait(A_WHILE);
    expect(toastQueue.visibleToasts).toHaveLength(0);
    await user.click(screen.getByRole('button', { name: '對話' }));
    await findToast(NAMED);
  });

  it('keeps clear of a dialog, and is there again where it stood', async () => {
    const { user } = await open([2, 'offerDesktopOnly']);
    const toast = await findToast(NAMED);
    const [question] = toastQueue.visibleToasts;
    expect(toast).not.toHaveAttribute('data-aside');
    await user.click(screen.getByRole('button', { name: '別的事' }));
    const dialog = await screen.findByRole('dialog', { name: '別的事' });
    await waitFor(() => expect(toast).toHaveAttribute('data-aside'));
    await close(user, dialog);
    await waitFor(() => expect(toast).not.toHaveAttribute('data-aside'));
    expect(toastQueue.visibleToasts).toEqual([question]);
  });

  it('does not come while a dialog is open', async () => {
    const { connection, user } = await open();
    await user.click(screen.getByRole('button', { name: '別的事' }));
    const dialog = await screen.findByRole('dialog', { name: '別的事' });
    act(() => connection.scenarios.engines(2, 'offerDesktopOnly'));
    await wait(A_WHILE);
    expect(toastQueue.visibleToasts).toHaveLength(0);
    await close(user, dialog);
    await findToast(NAMED);
  });

  it('is not asked about while somebody signs in', async () => {
    const { user } = await open([2, 'offerDesktopOnly'], [1, 'offerDesktopOnly']);
    const sheet = await authorize(user, about('Personal'));
    await wait(A_WHILE);
    expect(toastQueue.visibleToasts).toHaveLength(0);
    await close(user, sheet);
    await findToast(about('Work'));
  });

  it('is not asked about while that account is being signed in to out of sight', async () => {
    const { connection } = await open([2, 'offerBoth']);
    await findToast(NAMED);
    // As from the account's settings, which were closed again: agreeing here would call it off.
    let id = '';
    await act(async () => {
      const cli = { instance: ids.personal, engine: 'cli' } as const;
      ({ id } = await connection.client.call('engine.authorize', cli));
    });
    await wait(A_WHILE);
    expect(toastQueue.visibleToasts).toHaveLength(0);
    await act(async () => {
      await connection.client.call('engine.cancel', { id });
    });
    await findToast(NAMED);
  });
});

describe('「授權」 on that question', PATIENT, () => {
  it('authorizes Claude Desktop’s account in the sheet', async () => {
    const { sent, user } = await open([2, 'offerDesktopOnly']);
    const sheet = within(await authorize(user));
    expect(sheet.getByText('studio@example.com')).toBeVisible();
    expect(sent('engine.authorize')).toEqual([DESKTOP]);
    expect(screen.queryByText(NAMED)).toBeNull();
  });

  it('gives the keyboard back to where it was once the sheet is closed', async () => {
    const { user } = await open([2, 'offerDesktopOnly']);
    const box = screen.getByRole('textbox', { name: '訊息' });
    await user.type(box, '你');
    const sheet = await authorize(user);
    expect(box).not.toHaveFocus();
    await close(user, sheet);
    await waitFor(() => expect(box).toHaveFocus());
  });

  it('has the official page say who it is while nobody knows', async () => {
    const { sent, user } = await open([2, 'offerReturned']);
    const sheet = await authorize(user, UNNAMED, '授權 Personal 的對話');
    expect(within(sheet).getByText('在授權頁確認是哪個帳號，再同意。')).toBeVisible();
    expect(sheet).not.toHaveTextContent('@');
    expect(sent('engine.authorize')).toEqual([{ instance: ids.personal, engine: 'cli' }]);
  });

  it('says that it went well once the sheet is gone', async () => {
    inFront(true);
    const { user } = await open([2, 'offerDesktopOnly']);
    await authorize(user);
    await agree(user);
    expect(within(await findToast(DONE)).getByText('授權好了')).toBeVisible();
    expect(screen.queryByRole('dialog')).toBeNull();
    await wait(A_WHILE);
    expect(toastQueue.visibleToasts).toHaveLength(1);
  });

  it('names who really agreed, whoever that is', async () => {
    inFront(true);
    const { connection, user } = await open([2, 'offerUnnamed']);
    connection.scenarios.authorizationEnds('wrongAccount');
    await authorize(user, UNNAMED, '授權 Personal 的對話');
    await agree(user);
    await findToast('Personal 的對話可以用 someone@example.org 了。');
  });

  it('says where to pick it when conversations go on with the CLI’s account', async () => {
    inFront(true);
    const { user } = await open([2, 'offerBoth']);
    await authorize(user);
    await agree(user);
    await findToast(`${DONE}現在還是用 CLI，要換就在輸入框下方選「桌面版」。`);
  });

  it('keeps that until the window is in front again', async () => {
    const focus = inFront(false);
    const { user } = await open([2, 'offerDesktopOnly']);
    await authorize(user);
    await agree(user);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull(), { timeout: 4000 });
    await wait(200);
    expect(toastQueue.visibleToasts).toHaveLength(0);
    focus.mockReturnValue(true);
    act(() => void window.dispatchEvent(new Event('focus')));
    await findToast(DONE);
  });

  it('is over without a word once it is cancelled, and nothing is asked again', async () => {
    inFront(true);
    const view = await open([2, 'offerDesktopOnly']);
    const { sent, user } = view;
    const sheet = within(await authorize(user));
    expect(await sheet.findByRole('textbox', { name: '驗證碼' })).toBeVisible();
    await user.click(sheet.getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(standing(view)).toBe('cancelled'));
    await wait(A_WHILE);
    expect(sent('engine.cancel')).toEqual([{ id: expect.any(String) }]);
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });

  it('is asked again when it could not even start, and has nothing to say later', async () => {
    inFront(true);
    const view = await open([2, 'offerDesktopOnly']);
    const { connection, refused, user } = view;
    refused.add('engine.authorize');
    const sheet = within(await authorize(user));
    expect(await sheet.findByText('沒能完成授權')).toBeVisible();
    refused.clear();
    await user.click(sheet.getByRole('button', { name: '取消' }));
    await findToast(NAMED);
    // Authorized in the account's settings after all, where it shows.
    await act(async () => {
      await connection.client.call('engine.authorize', DESKTOP);
    });
    await agreeElsewhere(view);
    await wait(A_WHILE);
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });
});

describe('an authorization whose sheet was closed', PATIENT, () => {
  it('goes on, and says that it went well', async () => {
    inFront(true);
    const view = await open([2, 'offerDesktopOnly']);
    await close(view.user, await authorize(view.user));
    await agreeElsewhere(view);
    await findToast(DONE);
    await wait(A_WHILE);
    expect(toastQueue.visibleToasts).toHaveLength(1);
  });

  it('says that another account agreed, and follows the next try as well', async () => {
    inFront(true);
    const view = await open([2, 'offerDesktopOnly']);
    const { connection, sent, user } = view;
    connection.scenarios.authorizationEnds('wrongAccount');
    await close(user, await authorize(user));
    await agreeElsewhere(view);
    const toast = within(await findToast('同意的是另一個帳號'));
    expect(
      toast.getByText(
        '剛才同意的是 someone@example.org，桌面版登入的是 studio@example.com。剛才的登入已經退出。',
      ),
    ).toBeVisible();

    connection.scenarios.authorizationEnds('done');
    await user.click(toast.getByRole('button', { name: '再授權一次' }));
    await close(user, await screen.findByRole('dialog', { name: SHEET }));
    await agreeElsewhere(view);
    await findToast(DONE);
    expect(sent('engine.authorize')).toEqual([DESKTOP, DESKTOP]);
  });

  it('says what went wrong', async () => {
    inFront(true);
    const view = await open([2, 'offerDesktopOnly']);
    view.connection.scenarios.authorizationEnds('failed');
    await close(view.user, await authorize(view.user));
    await agreeElsewhere(view);
    const toast = within(await findToast('沒能授權 Personal 的對話'));
    expect(toast.getByText(/^代理伺服器「Osaka Home」沒有及時回應。/)).toBeVisible();
    expect(toast.getByRole('button', { name: '再授權一次' })).toBeVisible();
  });

  it('leads to the account’s proxy instead where nothing is stored for it', async () => {
    inFront(true);
    const { queryClient, user } = await open([2, 'offerDesktopOnly']);
    await close(user, await authorize(user));
    act(() => {
      queryClient.setQueryData<EngineAuthorization[]>(queryKeys.authorizations, (all) =>
        all?.map((one) => ({ ...one, state: { kind: 'failed', error: notStored('Taipei') } })),
      );
    });
    const toast = within(await findToast('沒能授權 Personal 的對話'));
    expect(toast.getByText(/^「Taipei」這個代理要重新填一次。/)).toBeVisible();
    expect(toast.queryByRole('button', { name: '再授權一次' })).toBeNull();
    await toWhatIsMissing(user, toast.getByRole('button', { name: EDIT_PROXY }));
  });

  it('says nothing of what the sheet said before it was closed', async () => {
    inFront(true);
    const view = await open([2, 'offerDesktopOnly']);
    const { connection, user } = view;
    connection.scenarios.authorizationEnds('failed');
    const sheet = await authorize(user);
    await agree(user);
    expect(await within(sheet).findByText('沒能完成授權')).toBeVisible();
    await close(user, sheet);
    await wait(A_WHILE);
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });

  it('follows the last one that was started in the sheet', async () => {
    inFront(true);
    const view = await open([2, 'offerDesktopOnly']);
    const { connection, user } = view;
    connection.scenarios.authorizationEnds('failed');
    const sheet = await authorize(user);
    await agree(user);
    await user.click(await within(sheet).findByRole('button', { name: '再授權一次' }));
    expect(await within(sheet).findByRole('textbox', { name: '驗證碼' })).toBeVisible();
    connection.scenarios.authorizationEnds('done');
    await close(user, sheet);
    await agreeElsewhere(view);
    await findToast(DONE);
  });

  it('leaves what went wrong to a conversation on screen that shows it', async () => {
    inFront(true);
    const view = await open([2, 'offerDesktopOnly']);
    const { connection, user } = view;
    connection.scenarios.authorizationEnds('wrongAccount');
    await close(user, await authorize(user));
    await user.click(await screen.findByRole('button', { name: '對話' }));
    await agreeElsewhere(view);
    await wait(A_WHILE);
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });

  it('says nothing where nobody agreed in time', async () => {
    inFront(true);
    const view = await open([2, 'offerDesktopOnly']);
    view.connection.scenarios.authorizationEnds('expired');
    await close(view.user, await authorize(view.user));
    await waitFor(() => expect(standing(view)).toBe('expired'));
    await wait(A_WHILE);
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });

  it('says nothing of an account that is gone', async () => {
    inFront(true);
    const view = await open([2, 'offerDesktopOnly']);
    const { queryClient, user } = view;
    await close(user, await authorize(user));
    act(() => applyEvent(queryClient, { event: 'instance.removed', data: { id: ids.personal } }));
    await agreeElsewhere(view);
    await wait(A_WHILE);
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });
});
