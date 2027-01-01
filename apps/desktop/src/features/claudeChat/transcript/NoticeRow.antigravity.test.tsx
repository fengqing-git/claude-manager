// What Antigravity's engine tells in a conversation, as the conversation shows it.
import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { showChat } from '../chatTestKit';
import { NoticeRow } from './SystemRows';

type Notice = Extract<ChatItem, { kind: 'notice' }>;

let tab = '';
let leave = () => {};
const openTab = (provider: Provider) => {
  tab = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true, provider });
};
beforeEach(() => openTab('antigravity'));
afterEach(() => {
  leave();
  leave = () => {};
  useChatStore.getState().remove(tab);
  useTerminalStore.getState().closeTab(tab);
});

function show(code: string, { detail = '', params }: Pick<Partial<Notice>, 'detail' | 'params'>) {
  const item: Notice = {
    kind: 'notice',
    id: 'n1',
    code: code as Notice['code'],
    detail,
    ...(params ? { params } : {}),
  };
  showChat(tab, { items: [item] });
  leave = renderWithProviders(<NoticeRow tabId={tab} item={item} />).unmount;
}

describe('what it stopped for, or left out', () => {
  it.each([
    ['turn_stopped_by_denial', '你拒絕了，這一輪就停在這裡。要它接著做，再說一句就行。'],
    ['agy_question_declined', 'Antigravity 問了一個問題。這裡還不能回答，已經替你跳過。'],
    ['agy_plugin_off', /^這裡用不了 Claude Manager 的工具和「規劃模式」/],
    ['agy_plugin_unsure', /^電腦太忙，沒能確認「規劃模式」/],
    ['agy_written_beside', '這段對話在別處（例如終端機）接著說過，那邊說的已經讀進來了。'],
  ])('is no error, and is said in words: %s', async (code, words) => {
    show(code, { detail: 'raw words' });
    expect(await screen.findByText(words)).toBeVisible();
    expect(screen.queryByRole('alert')).toBeNull();
    expect(screen.queryByText(/raw words|訊息沒有送出/)).toBeNull();
  });
});

describe('a turn that failed', () => {
  it.each([
    ['key_refused', /不接受這把金鑰/],
    ['signed_out', /要重新登入才能接著做/],
    ['suspended', /^Google 停用了/],
    ['usage_limit', /額度用完了/],
    ['kept_retrying', /格式不對/],
  ])('is told by the cause its engine names: %s', async (kind, words) => {
    show('turn_error', { detail: 'Some words of a service', params: { kind } });
    expect(await screen.findByRole('alert')).toHaveTextContent(words);
    expect(screen.queryByText(/本輪|因錯誤結束/)).toBeNull();
  });

  it('is told in the service’s words where no cause is named', async () => {
    show('turn_error', { detail: 'Some words of a service' });
    expect(await screen.findByRole('alert')).toHaveTextContent(/Some words of a service/);
  });

  it.each([
    [
      'Connection lost · There was a network issue connecting to the server, please try again.',
      '和 Antigravity 的連線出了問題，這一輪沒有做完。',
    ],
    [
      'SSL certificate error · Unable to establish a secure connection due to a TLS certificate error. Check your network proxy or system certificate settings.',
      '這個網路用了 Antigravity 不信任的憑證，連不上 Antigravity，這一輪沒有做完。',
    ],
    [
      'Overloaded · Our servers are experiencing high traffic right now, please try again in a minute. (agent executor error: generating and executing: Error 429, Details: [map[reason:MODEL_CAPACITY_EXHAUSTED]])',
      'Antigravity 的伺服器現在太忙，這一輪沒有做完。',
    ],
  ])('says why the service did not answer, and keeps its words: %s', async (detail, words) => {
    show('turn_error', { detail });
    expect(await screen.findByRole('alert')).toHaveTextContent(words);
    await userEvent.click(screen.getByRole('button', { name: '詳細資訊' }));
    expect(screen.getByText(detail)).toBeVisible();
  });

  it('names whose reading it was too long for', async () => {
    show('turn_error', { detail: 'Prompt is too long' });
    expect(await screen.findByRole('alert')).toHaveTextContent(
      '內容超過了 Antigravity 一次能讀的長度',
    );
  });

  it('is as it was for an agent whose engine names none', async () => {
    useTerminalStore.getState().closeTab(tab);
    openTab('codex');
    show('turn_error', { detail: 'Used up', params: { kind: 'usage_limit' } });
    expect(await screen.findByRole('alert')).toHaveTextContent(/Used up/);
  });
});
