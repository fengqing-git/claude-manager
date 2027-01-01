// A key that was turned down, where Codex works with a service of its settings' own: signing in to
// ChatGPT would hand that sign-in to the service.
import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import type { MockCodexCase } from '@/ipc/mock/codex/cases';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { showChat } from '../chatTestKit';
import { NoticeRow } from './SystemRows';

const REFUSED = 'API Error: 401 · unexpected status 401 Unauthorized: made up';
/** Only ever said of a sign-in, which there was before the service was set. */
const ENDED = 'API Error: 401 · Your access token could not be refreshed. Please sign in again.';
let tab = '';
let dispose = () => {};

beforeEach(() => {
  tab = useTerminalStore
    .getState()
    .openTab(2, 'claude', '/work', { chat: true, provider: 'codex' });
});

afterEach(() => {
  dispose();
  dispose = () => {};
  useChatStore.getState().remove(tab);
  useTerminalStore.getState().closeTab(tab);
});

/** `look` ends the look at the account's Codex, which waits until then. */
function open(codex: MockCodexCase, detail: string) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.codex.play(2, codex);
  const call = connection.client.call.bind(connection.client);
  let settle = (_: 'read' | 'failed') => {};
  const looked = new Promise<'read' | 'failed'>((resolve) => {
    settle = resolve;
  });
  const calls = vi.spyOn(connection.client, 'call');
  calls.mockImplementation(async (method, params) => {
    if (method === 'codex.refresh' && (await looked) === 'failed') {
      throw apiError('codex_server_failed', 'it is starting again');
    }
    return call(method, params as never);
  });
  const item: ChatItem = { kind: 'notice', id: 'e1', code: 'turn_error', detail };
  showChat(tab, { items: [{ kind: 'user', id: 'u1', text: '繼續', images: [] }, item] });
  const view = renderWithProviders(<NoticeRow tabId={tab} item={item} />, { connection });
  dispose = view.unmount;
  const asked = () => calls.mock.calls.map(([method]) => method as string);
  return {
    look: async (finds: MockCodexCase | 'failed') => {
      await waitFor(() => expect(asked()).toContain('codex.refresh'));
      await act(async () => {
        if (finds !== 'failed') connection.scenarios.codex.play(2, finds);
        settle(finds === 'failed' ? 'failed' : 'read');
      });
    },
  };
}

const signIn = () => screen.queryByRole('button', { name: '登入' });

describe('a key that was turned down', () => {
  it('sends nobody to sign in before it is known whose service that was', async () => {
    const { look } = open('signedInKey', REFUSED);
    expect(await screen.findByRole('alert')).toBeInTheDocument();
    expect(signIn()).toBeNull();
    await look('ownService');
    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent('你設定的服務沒有接受金鑰'),
    );
    expect(signIn()).toBeNull();
    expect(screen.getByRole('button', { name: '繼續' })).toBeEnabled();
  });

  it('is for a sign-in to replace where that was OpenAI', async () => {
    const { look } = open('signedInKey', REFUSED);
    await look('signedInKey');
    expect(await screen.findByRole('button', { name: '登入' })).toBeEnabled();
  });

  it('offers none for a service of its own that could not be looked at', async () => {
    const { look } = open('ownService', ENDED);
    await look('failed');
    expect(await screen.findByRole('button', { name: '繼續' })).toBeEnabled();
    expect(signIn()).toBeNull();
  });
});
