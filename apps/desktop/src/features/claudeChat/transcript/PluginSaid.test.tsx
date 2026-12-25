import { act, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { forgetPluginNames, useKeepPluginNames } from '@/features/plugins/pluginNames';
import { holdChatHost, releaseChatHost } from '@/features/terminal/chatHosts';
import { fakeClient, liveHost } from '@/features/terminal/heldTestKit';
import { markedAsPlugins } from '@/ipc/mock/pluginChats';
import { pluginIdOf } from '@/ipc/mock/pluginIds';
import type { PluginActor } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from '../ChatView';
import { addItems, showChat } from '../chatTestKit';

const TAB = 'tab-plugin';
const SNIPPETS: PluginActor = {
  id: pluginIdOf('prompt-snippets'),
  slug: 'prompt-snippets',
  name: 'Prompt Snippets',
};

function Chat() {
  useKeepPluginNames();
  return <ChatView tabId={TAB} folder="app" />;
}

async function view() {
  const rendered = renderWithProviders(<Chat />);
  const chat = await screen.findByRole('region', { name: 'Claude 對話' });
  return { ...rendered, chat };
}

beforeEach(() => {
  showChat(TAB);
});

afterEach(() => {
  releaseChatHost(TAB);
  forgetPluginNames();
});

describe('a plugin’s words in a conversation', () => {
  it('go under the plugin’s name, in a bubble that is not the person’s', async () => {
    const { chat } = await view();
    act(() =>
      addItems(
        TAB,
        {
          kind: 'user',
          id: 'said',
          text: markedAsPlugins({ ...SNIPPETS, name: 'Tidy' }, '先跑測試'),
          images: [],
        },
        { kind: 'assistant', id: 'reply', text: '好，我先跑測試。' },
      ),
    );
    const said = within(chat).getByText('先跑測試').closest('[data-item-id]') as HTMLElement;
    expect(said).toHaveAttribute('data-from', 'plugin');
    expect(within(said).getByText('插件「Tidy」說')).toBeInTheDocument();
    expect(within(chat).queryByText(/Message from plugin/)).toBeNull();
    expect(within(chat).queryByText(/<<<plugin/)).toBeNull();
  });

  it('leave what went in as one with them to whoever wrote it', async () => {
    const { chat } = await view();
    const tidy = markedAsPlugins({ ...SNIPPETS, name: 'Tidy' }, '先跑測試');
    const notes = markedAsPlugins({ ...SNIPPETS, name: 'Notes' }, '記下來了');
    const text = `${tidy}\n\n${notes}\n\n跑完就停。\n\n不要合併。`;
    act(() => addItems(TAB, { kind: 'user', id: 'both', text, images: [] }));
    const own = within(chat).getByText(/跑完就停。\s+不要合併。/);
    expect(own.className).toContain('bubble');
    expect(own.closest('[data-from]')).toBeNull();
    for (const [words, name] of [
      ['先跑測試', '插件「Tidy」說'],
      ['記下來了', '插件「Notes」說'],
    ] as const) {
      const said = within(chat).getByText(words).closest('[data-from]') as HTMLElement;
      expect(said).toHaveAttribute('data-from', 'plugin');
      expect(within(said).getByText(name)).toBeInTheDocument();
      expect(said).not.toContainElement(own);
    }
    // One item, for find and for whatever else goes to a row.
    const rows = chat.querySelectorAll('[data-item-id="both"]');
    expect(rows).toHaveLength(1);
    expect(rows[0]).toContainElement(own);
    expect(rows[0]).toContainElement(within(chat).getByText('先跑測試'));
  });

  it('name the plugin as the app does, in a conversation it opened', async () => {
    holdChatHost(
      TAB,
      liveHost({ id: TAB }, { engine: 'daemon', record: { madeFor: 'plugin', plugin: SNIPPETS } }),
      fakeClient().client,
    );
    const { chat } = await view();
    act(() =>
      addItems(TAB, {
        kind: 'user',
        id: 'said',
        text: markedAsPlugins(SNIPPETS, '列出還沒做完的 TODO'),
        images: [],
      }),
    );
    expect(await within(chat).findByText('插件「提示詞片語庫」說')).toBeInTheDocument();
    // Atop it, whose it is and what Claude may do there.
    const note = screen.getByRole('complementary', { name: '插件「提示詞片語庫」開的對話' });
    expect(note).toHaveTextContent('不會修改檔案、執行指令或連上網路');
  });

  it.each([
    ['in the person’s own conversation', null],
    ['in one a phone started', { madeFor: 'phone' }],
    ['in a crew member’s', { madeFor: 'team', team: 'gab123', goal: 'oab123', task: 'tab123' }],
  ] as const)('leave everyone else’s words as before, %s', async (_, record) => {
    if (record) {
      holdChatHost(TAB, liveHost({ id: TAB }, { engine: 'daemon', record }), fakeClient().client);
    }
    const { chat } = await view();
    act(() =>
      addItems(
        TAB,
        { kind: 'user', id: 'own', text: '先跑測試', images: [] },
        {
          kind: 'user',
          id: 'pilot',
          text: '[Message from your pilot (駕駛員)]\n\n補上文件',
          images: [],
        },
      ),
    );
    for (const words of ['先跑測試', /補上文件/]) {
      const row = within(chat).getByText(words).closest('[data-item-id]') as HTMLElement;
      expect(row).not.toHaveAttribute('data-from', 'plugin');
      expect(row.querySelector('[class*="bubble"]')).not.toBeNull();
    }
    expect(within(chat).queryByText(/插件/)).toBeNull();
    expect(screen.queryByRole('complementary', { name: /插件/ })).toBeNull();
  });
});
