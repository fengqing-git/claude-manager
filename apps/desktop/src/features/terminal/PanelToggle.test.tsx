import { act, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { showChat } from '@/features/claudeChat/chatTestKit';
import { apiError } from '@/ipc/errors';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useHostRefusals } from './hostRefusal';
import { PanelToggle } from './PanelToggle';
import { useTerminalStore } from './terminalStore';

const SIGNED_OUT = apiError('engine_signed_out', 'no', { engine: 'cli' });

const toggle = () => screen.getByRole('button', { name: /對話列表/ });
const dot = () => toggle().querySelector('[data-activity]')?.getAttribute('data-activity') ?? null;

/** Two tabs of the account in slot 1: the one on screen, and one beside it. */
async function open(isShown = false) {
  const { openTab, updateTab } = useTerminalStore.getState();
  const other = openTab(1, 'claude', '/work', { chat: true });
  const onScreen = openTab(1, 'claude', '/work', { chat: true });
  for (const id of [other, onScreen]) updateTab(id, { phase: 'ready' });
  renderWithProviders(
    <PanelToggle slot={1} active={onScreen} controls="list" isShown={isShown} onPress={() => {}} />,
  );
  await screen.findByRole('button', { name: /對話列表/ });
  return { other, onScreen };
}

const refuse = (id: string) =>
  act(() => useTerminalStore.getState().updateTab(id, { phase: 'failed', error: SIGNED_OUT }));

afterEach(() => {
  useTerminalStore.getState().closeAll();
  useChatStore.setState({ chats: {} });
  useHostRefusals.setState({ tabs: {} });
});

describe('the toggle of the hidden conversation list', () => {
  it('has a dot for another conversation that waits for a sign-in, before one with news', async () => {
    const { other } = await open();
    expect(dot()).toBeNull();
    act(() => showChat(other, { hasUnseenEnd: true }));
    expect(dot()).toBe('unseen');
    expect(toggle()).toHaveAccessibleName('顯示對話列表，有對話已完成，還沒看');
    refuse(other);
    expect(dot()).toBe('waiting');
    expect(toggle()).toHaveAccessibleName('顯示對話列表，有對話等你回答');
    // Signed in, it goes on.
    act(() => useTerminalStore.getState().updateTab(other, { phase: 'ready', error: null }));
    expect(dot()).toBe('unseen');
  });

  it('says nothing of the one on screen', async () => {
    const { onScreen } = await open();
    refuse(onScreen);
    expect(dot()).toBeNull();
  });

  it('has none while the list is there to say it', async () => {
    const { other } = await open(true);
    refuse(other);
    expect(dot()).toBeNull();
  });
});
