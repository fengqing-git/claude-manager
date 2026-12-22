import { act, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { MOCK_NEWER_MODELS } from '@/ipc/mock/claudeModels';
import { ids } from '@/ipc/mock/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useChatStore } from '../chatStore';
import { patchChat, showChat } from '../chatTestKit';
import { ModelPicker } from '../ModelPicker';
import { modelRows } from '../modelCatalog';

/** The slot of the account the tab is in. */
const SLOT = 1;

let connection: MockConnection;
let tabId = '';

beforeEach(() => {
  connection = createMockConnection({ live: false, latency: 0 });
  tabId = useTerminalStore.getState().openTab(SLOT, 'claude', '/work', { chat: true });
});

afterEach(() => {
  useTerminalStore.getState().closeTab(tabId);
  useChatStore.setState({ chats: {}, viewers: {} });
  connection.dispose();
});

function Picker() {
  const [isOpen, setIsOpen] = useState(false);
  return <ModelPicker tabId={tabId} isOpen={isOpen} onOpenChange={setIsOpen} />;
}

const show = () => renderWithProviders(<Picker />, { connection });

describe('a conversation that has not listed its models yet', () => {
  beforeEach(() => showChat(tabId, { modelChoices: [], efforts: null, model: 'opus' }));

  it('offers what the account’s Claude Code does, the earlier ones under 「更多模型」', async () => {
    const { user } = show();
    await user.click(await screen.findByRole('button', { name: /Opus 5\.6/ }));
    await screen.findByRole('menuitemradio', { name: /Opus 5\.6/ });
    expect(screen.getByRole('menuitemradio', { name: /Opus 5\.6/ })).toBeChecked();
    expect(screen.getAllByRole('menuitemradio')).toHaveLength(4);
    expect(screen.queryByRole('menuitemradio', { name: /Opus 5\.5/ })).toBeNull();
    await user.click(screen.getByRole('menuitem', { name: /更多模型/ }));
    expect(await screen.findByRole('menuitemradio', { name: /Opus 5\.5/ })).toBeInTheDocument();
  });

  it('asks again each time its menu opens, for its own account', async () => {
    const call = vi.spyOn(connection.client, 'call');
    const asked = () => call.mock.calls.filter(([method]) => method === 'claude.models');
    const { user } = show();
    const button = await screen.findByRole('button', { name: /Opus 5\.6/ });
    const before = asked().length;
    expect(asked()[0]?.[1]).toMatchObject({ instance: ids.work });
    await user.click(button);
    await waitFor(() => expect(asked()).toHaveLength(before + 1));
  });

  it('fills a menu that opened before the list was read', async () => {
    let answer = () => {};
    const reading = new Promise<void>((resolve) => {
      answer = resolve;
    });
    const { call } = connection.client;
    vi.spyOn(connection.client, 'call').mockImplementation(async (method, params) => {
      if (method === 'claude.models') await reading;
      return call.call(connection.client, method, params) as never;
    });
    const { user } = show();
    await user.click(await screen.findByRole('button', { name: /Opus/ }));
    await screen.findByRole('menuitem', { name: /更多模型/ });
    expect(screen.queryAllByRole('menuitemradio')).toHaveLength(0);
    answer();
    expect(await screen.findByRole('menuitemradio', { name: /Opus 5\.6/ })).toBeChecked();
  });

  it('keeps an open menu as it is, and lists what a newer Claude Code offers the next time', async () => {
    const { user } = show();
    const button = await screen.findByRole('button', { name: /Opus 5\.6/ });
    await user.click(button);
    await screen.findByRole('menuitemradio', { name: /Opus 5\.6/ });
    act(() => connection.scenarios.claudeCodeOffers(MOCK_NEWER_MODELS));
    // Only the button follows at once.
    await waitFor(() => expect(button).toHaveTextContent('Opus 6'));
    expect(screen.getByRole('menuitemradio', { name: /Opus 5\.6/ })).toBeChecked();
    expect(screen.queryByRole('menuitemradio', { name: /Opus 6/ })).toBeNull();
    await user.click(screen.getByRole('menuitem', { name: /思考強度/ }));
    await screen.findByRole('menuitemradio', { name: 'Max' });
    expect(screen.queryByRole('menuitemradio', { name: 'Ultra' })).toBeNull();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());

    await user.click(button);
    expect(await screen.findByRole('menuitemradio', { name: /Opus 6/ })).toBeChecked();
    await user.click(screen.getByRole('menuitem', { name: /思考強度/ }));
    expect(await screen.findByRole('menuitemradio', { name: 'Ultra' })).toBeInTheDocument();
    await user.click(screen.getByRole('menuitem', { name: /更多模型/ }));
    expect(await screen.findByRole('menuitemradio', { name: /Opus 5\.6/ })).toBeInTheDocument();
  });
});

it('goes by its own list once a conversation has one', async () => {
  showChat(tabId, { modelChoices: [], efforts: null });
  const { user } = show();
  await screen.findByRole('button', { name: /Opus 5\.5/ });
  act(() =>
    patchChat(tabId, {
      model: 'claude-saga-7-1',
      modelChoices: modelRows([{ id: 'saga', label: 'Saga 7.1', model: 'claude-saga-7-1' }]),
    }),
  );
  await user.click(await screen.findByRole('button', { name: /Saga 7\.1/ }));
  await screen.findByRole('menu');
  const [row, ...others] = screen.getAllByRole('menuitemradio');
  expect(row).toHaveAccessibleName('Saga 7.1');
  expect(others).toEqual([]);
});
