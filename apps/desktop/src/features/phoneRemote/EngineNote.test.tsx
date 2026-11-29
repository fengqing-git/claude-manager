import { screen, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { AdvancedSettings } from '@/features/settings/sections/AdvancedSettings';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import type { MockChatEngine } from '@/ipc/mock/chatService';
import type { MockRemoteScenario } from '@/ipc/mock/remote';
import type { ChatEnginePreference } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { PhoneRemoteSettings } from './PhoneRemoteSettings';

const live = vi.hoisted(() => ({ announce: vi.fn() }));
vi.mock('@/ui/LiveRegion', async (original) => ({
  ...(await original<typeof import('@/ui/LiveRegion')>()),
  announce: live.announce,
}));

const OFF = '要讓手機開新對話、傳訊息，請打開新版對話引擎';
const OFF_HINT = '打開後，之後開啟的對話分頁才會用它；已經開著的分頁，手機只能看、不能傳訊息。';
const OFF_WHERE = '這個選項也在「設定 › 進階」。';
const OFF_ALL = `${OFF} ${OFF_HINT}${OFF_WHERE}`;
const PAUSED = '伺服器暫停了新版對話引擎';
const PAUSED_HINT = '暫停期間，手機只能看對話，不能開新對話或傳訊息。';

/** The note's paragraph under its title: one, its sentences run on. */
function hintOf(title: string) {
  const hint = screen.getByText(title).nextElementSibling;
  if (!hint) throw new Error(`nothing follows ${title}`);
  return hint;
}
const TURN_ON = '打開新版對話引擎';
const ADVANCED = '新版對話引擎（測試中）';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

interface Setup {
  /** What the person chose before the page showed. */
  preference?: ChatEnginePreference;
  /** Calls of this method wait until the promise settles. */
  hold?: { method: MethodName; until: Promise<void> };
  /** Calls of this method fail. */
  fail?: MethodName;
  ui?: ReactNode;
}

function held() {
  let release = () => {};
  const until = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { release, until };
}

async function setup(scenario: MockRemoteScenario, engine: MockChatEngine, options: Setup = {}) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.phoneRemote(scenario);
  connection.scenarios.chatEngine(engine);
  if (options.preference) {
    await connection.client.call('prefs.update', { chatEngine: options.preference });
  }
  const original = connection.client.call.bind(connection.client) as Call;
  const calls: { method: MethodName; params: unknown }[] = [];
  vi.spyOn(connection.client, 'call').mockImplementation((async (method, params) => {
    calls.push({ method, params });
    if (options.hold?.method === method) await options.hold.until;
    if (options.fail === method) {
      throw new DaemonError(apiError('internal', 'the preferences could not be saved'));
    }
    return original(method, params);
  }) as typeof connection.client.call);
  const sent = (method: MethodName) =>
    calls.filter((entry) => entry.method === method).map((entry) => entry.params);
  const rendered = renderWithProviders(options.ui ?? <PhoneRemoteSettings />, { connection });
  // The page asked the daemon which engine new conversations start on.
  await waitFor(() => expect(sent('chat.hello')).not.toHaveLength(0));
  return { ...rendered, sent };
}

const toggle = () => screen.findByRole('switch', { name: '手機遙控' });
const toasts = () => toastQueue.visibleToasts.map((toast) => toast.content);

describe('設定 › 手機 and the new conversation engine', () => {
  beforeEach(() => {
    toastQueue.clear();
    live.announce.mockClear();
  });

  it('says nothing while phone remote control is off', async () => {
    const { unmount } = await setup('off', 'off');
    expect(await toggle()).not.toBeChecked();
    expect(screen.queryByText(OFF)).toBeNull();
    expect(screen.queryByRole('button', { name: TURN_ON })).toBeNull();
    unmount();
  });

  it.each([
    ['the build turns it on', 'on', undefined],
    ['the person turned it on', 'off', 'daemon'],
  ] as const)('says nothing while it is on: %s', async (_case, engine, preference) => {
    const { unmount } = await setup('idle', engine, { preference });
    expect(await screen.findByRole('heading', { name: '還沒有手機' })).toBeInTheDocument();
    expect(screen.queryByText(OFF)).toBeNull();
    expect(screen.queryByText(PAUSED)).toBeNull();
    unmount();
  });

  it('says phones need it, and turns it on in one press as 進階 does', async () => {
    const { user, sent, unmount } = await setup('connected', 'off', {
      ui: (
        <>
          <PhoneRemoteSettings />
          <AdvancedSettings />
        </>
      ),
    });
    expect(await screen.findByText(OFF)).toBeInTheDocument();
    const hint = hintOf(OFF);
    expect(hint).toHaveTextContent(`${OFF_HINT}${OFF_WHERE}`, { normalizeWhitespace: false });
    // The name the paragraph quotes is kept whole; nothing else is held together.
    expect(Array.from(hint.querySelectorAll('span'), (span) => span.textContent)).toEqual([
      '「設定 › 進階」',
    ]);
    const button = screen.getByRole('button', { name: TURN_ON });
    expect(button).toHaveAccessibleDescription(OFF_ALL);
    const advanced = await screen.findByRole('switch', { name: ADVANCED });
    await waitFor(() => expect(advanced).toBeEnabled());
    expect(advanced).not.toBeChecked();
    // The connection line under the switch stays what it was.
    expect(await toggle()).toHaveAccessibleDescription('已連線 · 1 支手機在線');

    const asked = sent('chat.hello').length;
    await user.click(button);
    expect(sent('prefs.update')).toEqual([{ chatEngine: 'daemon' }]);
    await waitFor(() => expect(screen.queryByText(OFF)).toBeNull());
    expect(advanced).toBeChecked();
    expect(toasts()).toContainEqual({
      title: '已打開新版對話引擎',
      description: '手機現在能開新對話，也能在新分頁傳訊息。',
      tone: 'success',
    });
    // The daemon is asked again, and agrees.
    await waitFor(() => expect(sent('chat.hello').length).toBeGreaterThan(asked));
    await waitFor(() => expect(advanced).toBeEnabled());
    expect(advanced).toBeChecked();
    expect(screen.queryByText(OFF)).toBeNull();
    unmount();
  });

  it('writes 自動 when that is what turns it on: the build’s default, turned off by the person', async () => {
    const { user, sent, connection: mock, unmount } = await setup('idle', 'on');
    expect(await screen.findByRole('heading', { name: '還沒有手機' })).toBeInTheDocument();
    expect(screen.queryByText(OFF)).toBeNull();
    // Turned off elsewhere, as from 進階 in another window.
    await mock.client.call('prefs.update', { chatEngine: 'app' });
    await user.click(await screen.findByRole('button', { name: TURN_ON }));
    expect(sent('prefs.update').at(-1)).toEqual({ chatEngine: 'auto' });
    await waitFor(() => expect(screen.queryByText(OFF)).toBeNull());
    unmount();
  });

  it.each([
    ['as the build has it', undefined],
    ['whatever the person chose', 'daemon'],
  ] as const)('only says so when the server paused it, %s', async (_case, preference) => {
    const { unmount } = await setup('idle', 'paused', { preference });
    expect(await screen.findByText(PAUSED)).toBeInTheDocument();
    expect(hintOf(PAUSED)).toHaveTextContent(PAUSED_HINT);
    expect(screen.queryByText(OFF)).toBeNull();
    expect(screen.queryByRole('button', { name: TURN_ON })).toBeNull();
    unmount();
  });

  it('tells while phone remote control is being turned on, and says it once it is on', async () => {
    const verified = held();
    const { user, sent, unmount } = await setup('off', 'off', {
      hold: { method: 'remote.setEnabled', until: verified.until },
    });
    const remote = await toggle();
    await user.click(remote);
    expect(await screen.findByText('等待系統驗證…')).toBeInTheDocument();
    expect(screen.getByText(OFF)).toBeInTheDocument();
    expect(live.announce).not.toHaveBeenCalledWith(OFF_ALL);

    verified.release();
    await waitFor(() => expect(remote).toBeChecked());
    expect(screen.getByText(OFF)).toBeInTheDocument();
    await waitFor(() => expect(live.announce).toHaveBeenCalledWith(OFF_ALL));
    // Nothing turns the engine on but the person.
    expect(sent('prefs.update')).toEqual([]);

    await user.click(remote);
    await waitFor(() => expect(screen.queryByText(OFF)).toBeNull());
    expect(live.announce.mock.calls.filter(([text]) => text.startsWith(OFF))).toHaveLength(1);
    unmount();
  });

  it('spins while the choice is saved', async () => {
    const saved = held();
    const { user, unmount } = await setup('idle', 'off', {
      hold: { method: 'prefs.update', until: saved.until },
    });
    const button = await screen.findByRole('button', { name: TURN_ON });
    await user.click(button);
    await waitFor(() => expect(button).toHaveAttribute('data-pending', 'true'));
    expect(screen.getByText(OFF)).toBeInTheDocument();
    saved.release();
    await waitFor(() => expect(screen.queryByText(OFF)).toBeNull());
    unmount();
  });

  it('stays, with the error as a notification, when the choice cannot be saved', async () => {
    const { user, unmount } = await setup('idle', 'off', { fail: 'prefs.update' });
    const button = await screen.findByRole('button', { name: TURN_ON });
    await user.click(button);
    await waitFor(() => expect(toasts().some((toast) => toast.tone === 'error')).toBe(true));
    expect(screen.getByText(OFF)).toBeInTheDocument();
    expect(button).not.toHaveAttribute('data-pending');
    expect(toasts().map((toast) => toast.title)).not.toContain('已打開新版對話引擎');
    unmount();
  });
});
