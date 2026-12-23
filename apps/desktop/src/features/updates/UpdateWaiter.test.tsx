import { act, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { keepLastPlace, lastPlace } from '@/app/lastPlace';
import { MainWindowLayout } from '@/app/MainWindowLayout';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { nextVersion } from '@/ipc/mock/updates';
import { renderWithProviders } from '@/test/renderWithProviders';
import { readChatsInProgress } from './chatsInProgress';
import { UpdateBanner } from './UpdateBanner';
import { UpdateWaiter } from './UpdateWaiter';
import { asking, END, forgetChats, openChat, START, tell } from './updateTestKit';
import { REQUIRED_WAIT_LIMIT_MS, SETTLE_MS, WAIT_LIMIT_MS } from './updateWait';
import { currentUpdateWait, resetUpdateWait, waitForTurns } from './updateWaitStore';

const NEXT = nextVersion(__APP_VERSION__);

beforeEach(() => {
  vi.useFakeTimers({
    shouldAdvanceTime: true,
    toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date'],
  });
});

afterEach(() => {
  forgetChats();
  vi.useRealTimers();
});

const MAIN_WINDOW = <MainWindowLayout />;

const pass = (milliseconds: number) => act(() => vi.advanceTimersByTimeAsync(milliseconds));

async function connect(scenario: 'ready' | 'installFails' = 'ready'): Promise<MockConnection> {
  const connection = createMockConnection({ live: false, latency: 0 });
  await connection.client.call('update.status', null);
  connection.scenarios.appUpdate(scenario);
  return connection;
}

/** `ui` beside the waiter; the main window brings its own. */
async function render(connection: MockConnection, ui: ReactNode = <UpdateBanner />) {
  const rendered = renderWithProviders(
    ui === MAIN_WINDOW ? (
      ui
    ) : (
      <>
        {ui}
        <UpdateWaiter />
      </>
    ),
    { connection },
  );
  await pass(0);
  return { ...rendered, user: userEvent.setup({ advanceTimers: vi.advanceTimersByTime }) };
}

/** 「這一輪結束後再更新」, pressed with the chats as they are now. */
function chooseToWait(isRequired = false): void {
  act(() => waitForTurns(NEXT, isRequired, readChatsInProgress()));
}

describe('waiting for turns to end before updating', () => {
  it('installs once the awaited turn ends and a moment has passed', async () => {
    const connection = await connect();
    const installUpdate = vi.spyOn(connection.host, 'installUpdate');
    const tabId = openChat(1, '修正登入流程', START);
    const { unmount } = await render(connection);
    chooseToWait();
    expect(await screen.findByText('還在等 1 段對話')).toBeInTheDocument();
    await pass(60_000);
    expect(installUpdate).not.toHaveBeenCalled();

    tell(tabId, END);
    await pass(1000);
    expect(installUpdate).not.toHaveBeenCalled();
    await pass(SETTLE_MS + 1000);
    expect(installUpdate).toHaveBeenCalledTimes(1);
    unmount();
  });

  it('keeps the place on screen for the new version, just moved to as it is', async () => {
    const connection = await connect();
    let kept: ReturnType<typeof lastPlace> = null;
    vi.spyOn(connection.host, 'installUpdate').mockImplementation(async () => {
      kept = lastPlace();
    });
    const tabId = openChat(1, '修正登入流程', START);
    const { unmount } = await render(connection);
    chooseToWait();
    tell(tabId, END);
    await pass(SETTLE_MS - 1000);
    keepLastPlace({ account: 'a-1', tab: tabId });
    expect(lastPlace()).toBeNull();
    await pass(2000);
    expect(kept).toEqual({ account: 'a-1', tab: tabId });
    unmount();
  });

  it('asks again, without installing, when another turn started meanwhile', async () => {
    const connection = await connect();
    const installUpdate = vi.spyOn(connection.host, 'installUpdate');
    const awaited = openChat(1, '修正登入流程', START);
    const other = openChat(2, '整理文件', START, END);
    const { user, unmount } = await render(connection);
    chooseToWait();
    tell(other, START);
    await pass(5000);
    tell(awaited, END);
    await pass(SETTLE_MS + 2000);
    expect(installUpdate).not.toHaveBeenCalled();
    expect(screen.getByText(`還沒更新到 ${NEXT}`)).toBeInTheDocument();
    expect(screen.getByText('又有對話開始工作')).toBeInTheDocument();

    // Asking again goes through the update sheet, where the dialog lists what runs now.
    await user.click(screen.getByRole('button', { name: '更新…' }));
    expect(await screen.findByRole('dialog', { name: `新版本 ${NEXT}` })).toBeInTheDocument();
    unmount();
  });

  it('waits through a question its turn asks, and asks again after half an hour', async () => {
    const connection = await connect();
    const installUpdate = vi.spyOn(connection.host, 'installUpdate');
    const tabId = openChat(1, '修正登入流程', START);
    const { unmount } = await render(connection);
    chooseToWait();
    tell(tabId, asking('p1'));
    await pass(5000);
    expect(screen.getByText('還在等 1 段對話，1 段在等你回答')).toBeInTheDocument();
    await pass(WAIT_LIMIT_MS);
    expect(installUpdate).not.toHaveBeenCalled();
    expect(screen.getByText(`還沒更新到 ${NEXT}`)).toBeInTheDocument();
    expect(screen.getByText('等了 30 分鐘，對話還沒結束')).toBeInTheDocument();

    // Closed, it goes the way the update's banner goes.
    await act(() => screen.getByRole('button', { name: '關閉' }).click());
    expect(screen.queryByText(`還沒更新到 ${NEXT}`)).toBeNull();
    expect(screen.queryByText(`新版本 ${NEXT} 已下載`)).toBeNull();
    expect(currentUpdateWait().kind).toBe('idle');
    unmount();
  });

  it('says why when the install it started fails', async () => {
    const connection = await connect('installFails');
    const tabId = openChat(1, '修正登入流程', START);
    const { unmount } = await render(connection);
    chooseToWait();
    tell(tabId, END);
    await pass(SETTLE_MS + 2000);
    expect(await screen.findByText(`更新到 ${NEXT} 沒有完成`)).toBeInTheDocument();
    expect(screen.getByText('無法更新 Claude Manager')).toBeInTheDocument();
    expect(currentUpdateWait()).toMatchObject({ kind: 'failed', version: NEXT });
    unmount();
  });

  it('ends when that version is no longer the one ready', async () => {
    const connection = await connect();
    openChat(1, '修正登入流程', START);
    const { unmount } = await render(connection);
    chooseToWait();
    await pass(1000);
    act(() => connection.scenarios.appUpdate('upToDate'));
    await pass(1000);
    expect(currentUpdateWait().kind).toBe('idle');
    unmount();
  });

  it('is gone after the app opens again: the update just shows as downloaded', async () => {
    const connection = await connect();
    const installUpdate = vi.spyOn(connection.host, 'installUpdate');
    const tabId = openChat(1, '修正登入流程', START);
    const { unmount } = await render(connection);
    chooseToWait();
    expect(await screen.findByText(`這一輪結束後更新到 ${NEXT}`)).toBeInTheDocument();
    // What a new launch of the app starts from: no wait in memory.
    act(() => resetUpdateWait());
    expect(await screen.findByText(`新版本 ${NEXT} 已下載`)).toBeInTheDocument();
    tell(tabId, END);
    await pass(SETTLE_MS + 5000);
    expect(installUpdate).not.toHaveBeenCalled();
    unmount();
  });
});

describe('a required update', () => {
  it('waits for its turns at most ten minutes, then installs whatever still runs', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await connection.client.call('update.status', null);
    connection.scenarios.appUpdate('required');
    connection.scenarios.appUpdate('ready');
    const installUpdate = vi.spyOn(connection.host, 'installUpdate');
    const asks = openChat(1, '要刪掉舊分支嗎', START);
    openChat(2, '跑完整測試', START);
    const { user, unmount } = await render(connection, MAIN_WINDOW);
    expect(
      await screen.findByRole('heading', { level: 1, name: '需要更新 Claude Manager' }),
    ).toBeInTheDocument();
    await user.click(await screen.findByRole('button', { name: '安裝並重新開啟' }));
    const confirm = await screen.findByRole('alertdialog', { name: '要安裝並重新開啟嗎？' });
    expect(confirm).toHaveTextContent('更新會中斷這 2 段對話。');
    expect(confirm).toHaveTextContent('最多等 10 分鐘，之後自動更新。');
    await user.click(within(confirm).getByRole('button', { name: '這一輪結束後再更新' }));
    expect(currentUpdateWait()).toMatchObject({ kind: 'waiting', isRequired: true });
    const status = (await screen.findByText(`這一輪結束後自動更新到 ${NEXT}`)).closest<HTMLElement>(
      '[role="status"]',
    );
    if (!status) throw new Error('no status');
    expect(status).toHaveTextContent('還在等 2 段對話，最多再等 10 分鐘');
    expect(within(status).getByRole('button', { name: '取消等待' })).toBeInTheDocument();

    // Nobody can answer behind this screen: a question ends the wait for that one.
    tell(asks, asking('p1'));
    await pass(5000);
    expect(status).toHaveTextContent('還在等 1 段對話');
    await pass(REQUIRED_WAIT_LIMIT_MS - 10_000);
    expect(installUpdate).not.toHaveBeenCalled();
    await pass(10_000);
    expect(installUpdate).toHaveBeenCalledTimes(1);
    unmount();
  });

  it('takes the shorter limit from when the server began to require the version', async () => {
    const connection = await connect();
    openChat(1, '修正登入流程', START);
    const { unmount } = await render(connection);
    chooseToWait();
    await pass(60_000);
    const requiredAt = Date.now();
    act(() => {
      connection.scenarios.appUpdate('required');
      connection.scenarios.appUpdate('ready');
    });
    await pass(1000);
    const wait = currentUpdateWait();
    expect(wait).toMatchObject({ kind: 'waiting', isRequired: true });
    if (wait.kind !== 'waiting') throw new Error('not waiting');
    expect(wait.deadline - requiredAt).toBeGreaterThanOrEqual(REQUIRED_WAIT_LIMIT_MS);
    expect(wait.deadline - requiredAt).toBeLessThan(REQUIRED_WAIT_LIMIT_MS + 2000);
    unmount();
  });
});
