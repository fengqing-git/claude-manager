import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import type { MockEngineCase } from '@/ipc/mock/engines';
import { renderWithProviders } from '@/test/renderWithProviders';
import { announce } from '@/ui/LiveRegion';
import { toastQueue } from '@/ui/Toast';
import { showChatPane } from './chatActions';
import { NO_MODES, type SessionModes } from './chatModel';
import { useChatStore } from './chatStore';
import { patchChat, setRunning, showChat, TEST_MODELS } from './chatTestKit';
import { sendMessage } from './composerSend';
import { switchEffort } from './effortSwitch';
import { ModelPicker } from './ModelPicker';
import { modelRows } from './modelCatalog';
import { switchModel } from './modelSwitch';
import { switchFast, switchOutputStyle } from './sessionModes';
import { switchUltracode } from './ultracodeControl';

vi.mock('./chatActions', () => ({
  showChatPane: vi.fn(),
}));
vi.mock('./effortSwitch', () => ({ switchEffort: vi.fn() }));

/** The CLI takes every switch: the session names the model asked for. */
const SWITCHED: Record<string, string> = {
  fable: 'claude-fable-5-2',
  haiku: 'claude-haiku-5-5',
  sonnet: 'claude-sonnet-5-5',
};
vi.mock('./modelSwitch', () => ({ switchModel: vi.fn() }));

vi.mock('./ultracodeControl', () => ({ switchUltracode: vi.fn() }));
vi.mock('./sessionModes', async (original) => ({
  ...(await original<typeof import('./sessionModes')>()),
  switchFast: vi.fn(),
  switchOutputStyle: vi.fn(),
}));
vi.mock('./composerSend', () => ({ sendMessage: vi.fn(async () => true) }));

vi.mock('@/ui/LiveRegion', () => ({ announce: vi.fn() }));

const TAB = 'tab';
const BUSY = '這一輪結束後才能切換';

function Picker() {
  const [isOpen, setIsOpen] = useState(false);
  return <ModelPicker tabId={TAB} isOpen={isOpen} onOpenChange={setIsOpen} />;
}

/** The CLI says the session now runs on `model`. */
function runOn(model: string) {
  patchChat(TAB, { model, pickedModel: null });
}

/** The CLI says the session thinks at `level`. */
function thinkAt(level: string) {
  patchChat(TAB, { effort: level });
}

function acceptSwitches() {
  vi.mocked(switchEffort)
    .mockReset()
    .mockImplementation(async (_tabId: string, level: string) => {
      thinkAt(level);
      return { status: 'done' };
    });
  vi.mocked(switchModel)
    .mockReset()
    .mockImplementation(async (tabId: string, value: string) => {
      patchChat(tabId, { model: SWITCHED[value] ?? value });
      return { status: 'done' };
    });
}

describe('ModelPicker', () => {
  beforeEach(() => {
    acceptSwitches();
    vi.mocked(announce).mockClear();
    toastQueue.clear();
    vi.mocked(switchUltracode).mockReset();
    vi.mocked(switchUltracode).mockResolvedValue({ status: 'done' });
    showChat(TAB);
  });

  const open = async (user: { click: (element: Element) => Promise<void> }) => {
    await user.click(await screen.findByRole('button', { name: /Opus 5\.5/ }));
    await screen.findByRole('menu');
  };

  it('lists every family with its version, and marks the current one', async () => {
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    expect(screen.getByRole('menuitemradio', { name: /Opus 5\.5/ })).toBeChecked();
    for (const name of [/Fable 5\.2/, /Sonnet 5\.5/, /Haiku 5\.5/]) {
      expect(screen.getByRole('menuitemradio', { name })).not.toBeChecked();
    }
  });

  it('leaves out what this account’s CLI does not offer', async () => {
    patchChat(TAB, { modelChoices: TEST_MODELS.filter((row) => row.value !== 'fable') });
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    expect(screen.queryByRole('menuitemradio', { name: /Fable/ })).toBeNull();
    expect(screen.getByRole('menuitemradio', { name: /Sonnet 5\.5/ })).toBeInTheDocument();
  });

  it('shows what Claude Code lists, with what each model is for', async () => {
    patchChat(TAB, {
      modelChoices: [
        { value: 'opus', name: 'Opus 5.5', description: 'Best for everyday tasks' },
        { value: 'sonnet', name: 'Sonnet 6', description: 'Efficient' },
      ],
    });
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    expect(screen.getByText('Best for everyday tasks')).toBeInTheDocument();
    expect(screen.getByRole('menuitemradio', { name: /Sonnet 6/ })).toBeInTheDocument();
    expect(screen.queryByRole('menuitemradio', { name: /Fable/ })).toBeNull();
    expect(screen.getByRole('menuitemradio', { name: /Opus 5\.5/ })).toBeChecked();
  });

  it('switches by click, and the button follows', async () => {
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    await user.click(screen.getByRole('menuitemradio', { name: /Fable 5\.2/ }));
    expect(switchModel).toHaveBeenCalledWith(TAB, 'fable');
    expect(await screen.findByRole('button', { name: /Fable 5\.2/ })).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
  });

  it('switches by the number beside a row', async () => {
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    fireEvent.keyDown(screen.getByRole('menu'), { key: '4' });
    expect(switchModel).toHaveBeenCalledWith(TAB, 'haiku');
  });

  it('does not take a number pressed in a submenu for a model', async () => {
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    await user.click(screen.getByRole('menuitem', { name: /更多模型/ }));
    fireEvent.keyDown(await screen.findByRole('menuitemradio', { name: /Opus 4\.8/ }), {
      key: '2',
    });
    await user.click(screen.getByRole('menuitem', { name: /思考強度/ }));
    fireEvent.keyDown(await screen.findByRole('menuitemcheckbox', { name: /Ultracode/ }), {
      key: '2',
    });
    expect(switchModel).not.toHaveBeenCalled();
    expect(screen.getAllByRole('menu').length).toBeGreaterThan(0);
  });

  it('reaches older models through the submenu', async () => {
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    await user.click(screen.getByRole('menuitem', { name: /更多模型/ }));
    await user.click(await screen.findByRole('menuitemradio', { name: /Opus 4\.8/ }));
    expect(switchModel).toHaveBeenCalledWith(TAB, 'claude-opus-4-8');
    expect(await screen.findByRole('button', { name: /Opus 4\.8/ })).toBeInTheDocument();
  });

  it('keeps a model of 「更多模型」 beside its name while it is the one in use', async () => {
    runOn('claude-opus-4-8');
    const { user } = renderWithProviders(<Picker />);
    await user.click(await screen.findByRole('button', { name: /Opus 4\.8/ }));
    const more = await screen.findByRole('menuitem', { name: /更多模型/ });
    expect(more).toHaveTextContent('Opus 4.8');
    await user.click(more);
    expect(await screen.findByRole('menuitemradio', { name: /Opus 4\.8/ })).toBeChecked();
  });

  it('does not mistake the submenu rows for models', async () => {
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    await user.click(screen.getByRole('menuitem', { name: /思考強度/ }));
    await screen.findByRole('menuitemradio', { name: 'Max' });
    expect(switchModel).not.toHaveBeenCalled();
  });

  it('says a new session keeps the model too, as the CLI does', async () => {
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    expect(screen.getByText('模型 · 新對話也會沿用')).toBeInTheDocument();
  });

  it('leaves no note when the cache had nothing to lose', async () => {
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    await user.click(screen.getByRole('menuitemradio', { name: /Haiku 5\.5/ }));
    await waitFor(() => expect(switchModel).toHaveBeenCalled());
    expect(useChatStore.getState().chats[TAB]?.items.some((item) => item.kind === 'notice')).toBe(
      false,
    );
  });

  it('says once the CLI has switched, from the next message on', async () => {
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    await user.click(screen.getByRole('menuitemradio', { name: /Sonnet 5\.5/ }));
    await waitFor(() =>
      expect(announce).toHaveBeenLastCalledWith('已改用 Sonnet 5.5，下一則訊息起生效'),
    );
    expect(screen.getByRole('button', { name: /Sonnet 5\.5/ })).toBeInTheDocument();
  });

  it('shows the model on its way, and goes back to the CLI’s when it refuses', async () => {
    let refuse: (result: { status: 'failed'; refusal: string }) => void = () => {};
    vi.mocked(switchModel).mockImplementation((tabId, value) => {
      patchChat(tabId, { switchingModel: value });
      return new Promise((resolve) => {
        refuse = (result) => {
          patchChat(tabId, { switchingModel: null });
          resolve(result);
        };
      });
    });
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    await user.click(screen.getByRole('menuitemradio', { name: /Haiku 5\.5/ }));
    expect(await screen.findByRole('button', { name: /Haiku 5\.5/ })).toBeInTheDocument();
    act(() => refuse({ status: 'failed', refusal: 'API error: 503 · model not changed' }));
    expect(await screen.findByText('無法切換到 Haiku 5.5')).toBeInTheDocument();
    expect(screen.getByText('API error: 503 · model not changed')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Opus 5\.5/ })).toBeInTheDocument();
    expect(announce).not.toHaveBeenCalled();
  });

  it('says the CLI has yet to answer a switch, not that it failed', async () => {
    vi.mocked(switchModel).mockResolvedValue({ status: 'unconfirmed' });
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    await user.click(screen.getByRole('menuitemradio', { name: /Fable 5\.2/ }));
    expect(await screen.findByText('模型尚未確認')).toBeInTheDocument();
  });

  it('runs nothing for the model already in force', async () => {
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    await user.click(screen.getByRole('menuitemradio', { name: /Opus 5\.5/ }));
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    expect(switchModel).not.toHaveBeenCalled();
  });

  it('switches only between turns, and says why', async () => {
    setRunning(TAB, true);
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    const row = screen.getByRole('menuitemradio', { name: /Sonnet 5\.5/ });
    expect(row).toHaveAttribute('aria-disabled', 'true');
    expect(row.querySelector('[title]')?.getAttribute('title')).toBe(BUSY);
    fireEvent.keyDown(screen.getByRole('menu'), { key: '2' });
    await user.click(row);
    expect(switchModel).not.toHaveBeenCalled();
  });

  it('follows a switch the CLI made by itself', async () => {
    renderWithProviders(<Picker />);
    await screen.findByRole('button', { name: /Opus 5\.5/ });
    act(() => runOn('claude-haiku-5-5'));
    expect(screen.getByRole('button', { name: /Haiku 5\.5/ })).toBeInTheDocument();
  });

  it('names the effort levels in English, in every language', async () => {
    const { user } = renderWithProviders(<Picker />);
    await open(user);
    await user.click(screen.getByRole('menuitem', { name: /思考強度/ }));
    for (const level of ['Low', 'Medium', 'High', 'Extra', 'Max']) {
      expect(await screen.findByRole('menuitemradio', { name: level })).toBeInTheDocument();
    }
  });

  describe('a model and an effort nobody here knows', () => {
    const efforts = ['low', 'high', 'ultra'];
    const newer = modelRows([
      { id: 'opus', label: 'Opus 6', model: 'claude-opus-6', efforts, hasFast: true },
      { id: 'haiku', label: 'Haiku 6', model: 'claude-haiku-6', efforts: [], hasFast: false },
      { id: 'claude-opus-5-6', label: 'Opus 5.6', efforts: ['low', 'high'], isOlder: true },
    ]);

    it('show in a conversation taken up, by the names Claude Code gave them', async () => {
      patchChat(TAB, {
        model: 'claude-opus-6',
        effort: 'ultra',
        modelChoices: newer,
        efforts,
      });
      const { user } = renderWithProviders(<Picker />);
      const button = await screen.findByRole('button', { name: /Opus 6/ });
      expect(button).toHaveTextContent('Ultra');
      await user.click(button);
      expect(await screen.findByRole('menuitemradio', { name: /Opus 6/ })).toBeChecked();
      await user.click(screen.getByRole('menuitem', { name: /思考強度/ }));
      expect(await screen.findByRole('menuitemradio', { name: 'Ultra' })).toBeChecked();
      const levels = screen.getAllByRole('menu').at(-1) as HTMLElement;
      const names = within(levels).getAllByRole('menuitemradio');
      expect(names.map((row) => row.textContent)).toEqual(['Low', 'High', 'Ultra']);
      await user.click(screen.getByRole('menuitemradio', { name: 'Low' }));
      expect(switchEffort).toHaveBeenCalledWith(TAB, 'low');
    });

    it('leave out the efforts of a model that takes none', async () => {
      patchChat(TAB, { model: 'claude-haiku-6', modelChoices: newer, efforts: [] });
      const { user } = renderWithProviders(<Picker />);
      const button = await screen.findByRole('button', { name: /Haiku 6/ });
      expect(button).not.toHaveTextContent('High');
      await user.click(button);
      await screen.findByRole('menu');
      expect(screen.queryByRole('menuitem', { name: /思考強度/ })).toBeNull();
    });

    it('follow the list where the conversation did not say its efforts', async () => {
      patchChat(TAB, { model: 'claude-opus-5-6', modelChoices: newer, efforts: null });
      const { user } = renderWithProviders(<Picker />);
      await user.click(await screen.findByRole('button', { name: /Opus 5\.6/ }));
      await user.click(await screen.findByRole('menuitem', { name: /思考強度/ }));
      await screen.findByRole('menuitemradio', { name: 'High' });
      expect(screen.queryByRole('menuitemradio', { name: 'Ultra' })).toBeNull();
    });
  });

  describe('a model by its id', () => {
    type User = ReturnType<typeof renderWithProviders>['user'];
    const openForm = async (user: User) => {
      await open(user);
      await user.click(screen.getByRole('menuitem', { name: /更多模型/ }));
      await user.click(await screen.findByRole('menuitemradio', { name: '輸入模型編號…' }));
      const dialog = await screen.findByRole('dialog', { name: '輸入模型編號' });
      const field = within(dialog).getByRole('textbox', { name: '模型編號' });
      return { dialog, field };
    };

    it('is asked for in a small sheet, named while it is typed, and switched to', async () => {
      const { user } = renderWithProviders(<Picker />);
      const { dialog, field } = await openForm(user);
      expect(field).toHaveFocus();
      expect(within(dialog).getByRole('button', { name: '使用' })).toBeDisabled();
      await user.type(field, ' claude-saga-7-1');
      expect(within(dialog).getByText('Saga 7.1')).toBeInTheDocument();
      await user.keyboard('{Enter}');
      expect(switchModel).toHaveBeenCalledWith(TAB, 'claude-saga-7-1');
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
      expect(await screen.findByRole('button', { name: /Saga 7\.1/ })).toBeInTheDocument();
    });

    it('says what an id may be made of, once one was given', async () => {
      const { user } = renderWithProviders(<Picker />);
      const { dialog, field } = await openForm(user);
      await user.type(field, 'opus 6; ls');
      expect(field).not.toBeInvalid();
      await user.keyboard('{Enter}');
      expect(field).toBeInvalid();
      expect(within(dialog).getByText(/編號只能有英文字母、數字/)).toBeInTheDocument();
      expect(switchModel).not.toHaveBeenCalled();
      await user.clear(field);
      await user.type(field, 'claude-opus-6');
      expect(field).not.toBeInvalid();
    });

    it('goes with Escape, and nothing is switched', async () => {
      const { user } = renderWithProviders(<Picker />);
      await openForm(user);
      await user.keyboard('{Escape}');
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
      expect(switchModel).not.toHaveBeenCalled();
    });

    it('waits for the turn to end', async () => {
      setRunning(TAB, true);
      const { user } = renderWithProviders(<Picker />);
      await open(user);
      await user.click(screen.getByRole('menuitem', { name: /更多模型/ }));
      const row = await screen.findByRole('menuitemradio', { name: '輸入模型編號…' });
      expect(row).toHaveAttribute('aria-disabled', 'true');
    });
  });

  describe('effort', () => {
    type User = ReturnType<typeof renderWithProviders>['user'];
    const openLevels = async (user: User) => {
      await open(user);
      await user.click(screen.getByRole('menuitem', { name: /思考強度/ }));
      await screen.findByRole('menuitemradio', { name: 'Max' });
    };

    it('says new tabs in this folder keep it, and marks the level in force', async () => {
      const { user } = renderWithProviders(<Picker />);
      await openLevels(user);
      expect(screen.getByText('思考強度 · 此資料夾')).toBeInTheDocument();
      expect(screen.getByRole('menuitemradio', { name: 'High' })).toBeChecked();
    });

    it('switches with /effort, and says once the CLI has set it', async () => {
      const { user } = renderWithProviders(<Picker />);
      await openLevels(user);
      await user.click(screen.getByRole('menuitemradio', { name: 'Max' }));
      expect(switchEffort).toHaveBeenCalledWith(TAB, 'max');
      await waitFor(() =>
        expect(announce).toHaveBeenLastCalledWith('思考強度改為 Max，下一則訊息起生效'),
      );
      expect(screen.getByRole('button', { name: /Opus 5\.5/ })).toHaveTextContent('Max');
    });

    it('shows the level on its way, and goes back to the CLI’s when it refuses', async () => {
      let refuse: () => void = () => {};
      vi.mocked(switchEffort).mockImplementation((tabId, level) => {
        patchChat(tabId, { switchingEffort: level });
        return new Promise((resolve) => {
          refuse = () => {
            patchChat(tabId, { switchingEffort: null });
            resolve({ status: 'failed', refusal: 'Unknown option: low.' });
          };
        });
      });
      const { user } = renderWithProviders(<Picker />);
      await openLevels(user);
      await user.click(screen.getByRole('menuitemradio', { name: 'Low' }));
      const button = screen.getByRole('button', { name: /Opus 5\.5/ });
      await waitFor(() => expect(button).toHaveTextContent('Low'));
      act(() => refuse());
      expect(await screen.findByText('無法把思考強度改為 Low')).toBeInTheDocument();
      expect(screen.getByText('Unknown option: low.')).toBeInTheDocument();
      expect(button).toHaveTextContent('High');
      expect(announce).not.toHaveBeenCalled();
    });

    it('says the CLI has yet to answer, not that it failed', async () => {
      vi.mocked(switchEffort).mockResolvedValue({ status: 'unconfirmed' });
      const { user } = renderWithProviders(<Picker />);
      await openLevels(user);
      await user.click(screen.getByRole('menuitemradio', { name: 'Medium' }));
      expect(await screen.findByText('思考強度尚未確認')).toBeInTheDocument();
    });

    it('runs nothing for the level already in force', async () => {
      const { user } = renderWithProviders(<Picker />);
      await openLevels(user);
      await user.click(screen.getByRole('menuitemradio', { name: 'High' }));
      await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
      expect(switchEffort).not.toHaveBeenCalled();
    });

    it('switches only between turns, and says why', async () => {
      setRunning(TAB, true);
      const { user } = renderWithProviders(<Picker />);
      await openLevels(user);
      const row = screen.getByRole('menuitemradio', { name: 'Low' });
      expect(row).toHaveAttribute('aria-disabled', 'true');
      expect(row.querySelector('[title]')?.getAttribute('title')).toBe(BUSY);
      await user.click(row);
      expect(switchEffort).not.toHaveBeenCalled();
    });

    it('follows an /effort typed in the terminal', async () => {
      renderWithProviders(<Picker />);
      const button = await screen.findByRole('button', { name: /Opus 5\.5/ });
      expect(button).toHaveTextContent('High');
      act(() => thinkAt('low'));
      expect(button).toHaveTextContent('Low');
    });
  });

  describe('Ultracode', () => {
    type User = Parameters<typeof open>[0];

    const openEffort = async (user: User) => {
      await open(user);
      await user.click(screen.getByRole('menuitem', { name: /思考強度/ }));
      return screen.findByRole('menuitemcheckbox', { name: /Ultracode/ });
    };

    it('sits under the levels, off to begin with, with nothing but its name', async () => {
      const { user } = renderWithProviders(<Picker />);
      const row = await openEffort(user);
      expect(row).not.toBeChecked();
      expect(row).toHaveTextContent(/^Ultracode$/);
      expect(row).toHaveAttribute('data-accent');
      const levels = screen.getByRole('menuitemradio', { name: 'Max' });
      expect(levels.compareDocumentPosition(row)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
      expect(screen.getAllByRole('separator').length).toBeGreaterThan(0);
    });

    it('has a check mark when on', async () => {
      patchChat(TAB, { isUltracode: true });
      const { user } = renderWithProviders(<Picker />);
      const row = await openEffort(user);
      expect(row).toBeChecked();
      expect(row.querySelector('svg')).not.toBeNull();
    });

    it('turns on and off without touching the level', async () => {
      thinkAt('high');
      const { user } = renderWithProviders(<Picker />);
      await user.click(await openEffort(user));
      expect(switchUltracode).toHaveBeenCalledWith(TAB, true);
      expect(switchEffort).not.toHaveBeenCalled();
      await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());

      act(() => patchChat(TAB, { isUltracode: true }));
      const again = await openEffort(user);
      expect(screen.getByRole('menuitemradio', { name: 'High' })).toBeChecked();
      await user.click(again);
      expect(switchUltracode).toHaveBeenLastCalledWith(TAB, false);
      expect(switchEffort).not.toHaveBeenCalled();
    });

    it('still picks a level beside it, and that leaves Ultracode alone', async () => {
      patchChat(TAB, { isUltracode: true });
      const { user } = renderWithProviders(<Picker />);
      await openEffort(user);
      await user.click(screen.getByRole('menuitemradio', { name: 'Low' }));
      expect(switchEffort).toHaveBeenCalledWith(TAB, 'low');
      expect(switchUltracode).not.toHaveBeenCalled();
    });

    it('cannot be switched while a turn runs, and says why', async () => {
      setRunning(TAB, true);
      const { user } = renderWithProviders(<Picker />);
      const row = await openEffort(user);
      expect(row).toHaveAttribute('aria-disabled', 'true');
      expect(row.querySelector('[title]')).toHaveAttribute('title', BUSY);
      await user.click(row);
      expect(switchUltracode).not.toHaveBeenCalled();
    });

    it('closes the menu at once, so that the effect can be seen', async () => {
      vi.mocked(switchUltracode).mockImplementation(() => new Promise(() => {}));
      const { user } = renderWithProviders(<Picker />);
      await user.click(await openEffort(user));
      await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
      expect(switchUltracode).toHaveBeenCalledWith(TAB, true);
    });

    it('leaves a second press during a switch to the switch, which turns it away', async () => {
      vi.mocked(switchUltracode).mockResolvedValue({ status: 'busy' });
      const { user } = renderWithProviders(<Picker />);
      await user.click(await openEffort(user));
      await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
      await user.click(await openEffort(user));
      await waitFor(() => expect(switchUltracode).toHaveBeenCalledTimes(2));
      expect(screen.queryByText('無法切換 Ultracode')).toBeNull();
      expect(announce).not.toHaveBeenCalled();
    });

    it('announces what it became, for when the menu has closed', async () => {
      const { user } = renderWithProviders(<Picker />);
      await user.click(await openEffort(user));
      await waitFor(() => expect(announce).toHaveBeenLastCalledWith('Ultracode 已開啟'));
      await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
      act(() => patchChat(TAB, { isUltracode: true }));
      await user.click(await openEffort(user));
      await waitFor(() => expect(announce).toHaveBeenLastCalledWith('Ultracode 已關閉'));
    });

    it('does not announce a switch that failed', async () => {
      vi.mocked(switchUltracode).mockResolvedValue({ status: 'failed', refusal: null });
      const { user } = renderWithProviders(<Picker />);
      await user.click(await openEffort(user));
      expect(await screen.findByText('無法切換 Ultracode')).toBeInTheDocument();
      expect(announce).not.toHaveBeenCalled();
    });

    it('says the CLI has yet to answer, not that it failed', async () => {
      vi.mocked(switchUltracode).mockResolvedValue({ status: 'unconfirmed' });
      const { user } = renderWithProviders(<Picker />);
      await user.click(await openEffort(user));
      expect(await screen.findByText('Ultracode 尚未確認')).toBeInTheDocument();
      expect(await screen.findByText(/稍後可能仍會生效/)).toBeInTheDocument();
      expect(screen.queryByText('無法切換 Ultracode')).toBeNull();
      expect(announce).not.toHaveBeenCalled();
    });

    it('says nothing when a second switch was simply turned away', async () => {
      vi.mocked(switchUltracode).mockResolvedValue({ status: 'busy' });
      const { user } = renderWithProviders(<Picker />);
      await user.click(await openEffort(user));
      await waitFor(() => expect(switchUltracode).toHaveBeenCalled());
      expect(screen.queryByText('無法切換 Ultracode')).toBeNull();
    });

    it('shows the CLI\u2019s refusal when it fails', async () => {
      const refusal = 'Ultracode needs dynamic workflows enabled.';
      vi.mocked(switchUltracode).mockResolvedValue({ status: 'failed', refusal });
      const { user } = renderWithProviders(<Picker />);
      await user.click(await openEffort(user));
      expect(await screen.findByText('無法切換 Ultracode')).toBeInTheDocument();
      expect(await screen.findByText(refusal)).toBeInTheDocument();
    });

    it('names the effort and Ultracode on the button', async () => {
      thinkAt('xhigh');
      renderWithProviders(<Picker />);
      const button = await screen.findByRole('button', { name: /Opus 5\.5/ });
      expect(button).toHaveTextContent('Extra');
      expect(button).not.toHaveTextContent('Ultracode');
      act(() => patchChat(TAB, { isUltracode: true }));
      expect(button).toHaveTextContent('Extra');
      const label = screen.getByText('Ultracode');
      expect(button).toContainElement(label);
      expect(label).toHaveAttribute('data-flash');
    });

    it('leaves the button quiet in a tab where it was already on', async () => {
      patchChat(TAB, { isUltracode: true });
      renderWithProviders(<Picker />);
      expect(await screen.findByText('Ultracode')).not.toHaveAttribute('data-flash');
    });
  });
});

function setModes(patch: Partial<SessionModes>) {
  useChatStore.setState((state) => {
    const chat = state.chats[TAB];
    if (!chat) throw new Error('no chat');
    return { chats: { ...state.chats, [TAB]: { ...chat, modes: { ...chat.modes, ...patch } } } };
  });
}

const startTurn = () => setRunning(TAB, true);

describe('ModelPicker, with a limit of the plan reached', () => {
  let opened = '';
  let dispose = () => {};

  afterEach(() => {
    dispose();
    dispose = () => {};
    useTerminalStore.getState().closeTab(opened);
  });

  async function warns(which: MockEngineCase) {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.engines(2, which);
    opened = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true });
    showChat(opened);
    const rateLimits = [{ kind: 'seven_day', percentUsed: 100, resetsAt: null }];
    const usage = { contextTokens: null, contextWindow: null, contextPercent: null, costUsd: null };
    patchChat(opened, { usage: { ...usage, rateLimits } as never });
    const view = renderWithProviders(
      <ModelPicker tabId={opened} isOpen={false} onOpenChange={vi.fn()} />,
      { connection },
    );
    dispose = view.unmount;
    const button = await screen.findByRole('button', { name: /Opus 5\.5/ });
    // Which account the tab is of is read first.
    await waitFor(() => expect(view.queryClient.getQueryCache().getAll()).not.toHaveLength(0));
    await waitFor(() => expect(view.queryClient.isFetching()).toBe(0));
    return () => button.querySelector('.lucide-triangle-alert') !== null;
  }

  it.each<[MockEngineCase, boolean]>([
    ['cliOnly', true],
    // A long-lived token is a plan's.
    ['cliToken', true],
    ['cliApi', false],
    ['cliApiBefore', false],
  ])('warns only where it works with a plan: %s', async (which, isWarned) => {
    const isWarning = await warns(which);
    await waitFor(() => expect(isWarning()).toBe(isWarned));
  });
});

describe('ModelPicker, fast mode and the output style', () => {
  beforeEach(() => {
    acceptSwitches();
    vi.mocked(announce).mockClear();
    vi.mocked(sendMessage).mockClear();
    vi.mocked(showChatPane).mockClear();
    vi.mocked(switchFast).mockReset().mockResolvedValue({ status: 'done' });
    vi.mocked(switchOutputStyle).mockReset().mockResolvedValue({ status: 'done' });
    toastQueue.clear();
    showChat(TAB);
    setModes(NO_MODES);
  });

  type User = ReturnType<typeof renderWithProviders>['user'];

  const open = async (user: User) => {
    await user.click(await screen.findByRole('button', { name: /Opus 5\.5/ }));
    await screen.findByRole('menu');
  };
  const fastRow = () => screen.getByRole('menuitemcheckbox', { name: /快速模式/ });
  const styleRow = () => screen.getByRole('menuitem', { name: /輸出風格/ });
  const hintOf = (row: HTMLElement) => row.querySelector('[title]')?.getAttribute('title');
  const openStyles = async (user: User) => {
    await open(user);
    await user.click(styleRow());
    await screen.findByRole('menuitemradio', { name: '預設' });
    return screen.getAllByRole('menu').at(-1) as HTMLElement;
  };

  /** What Claude Code says of some models' fast mode; it says nothing of the others. */
  const sayFast = (said: Readonly<Record<string, boolean>>) =>
    patchChat(TAB, {
      modelChoices: TEST_MODELS.map((row) => {
        const hasFast = said[row.value];
        return hasFast === undefined ? row : { ...row, hasFast };
      }),
    });

  describe('fast mode', () => {
    it('sits under the effort row with what it costs, off to begin with', async () => {
      const { user } = renderWithProviders(<Picker />);
      await open(user);
      const row = fastRow();
      expect(row).not.toBeChecked();
      expect(row).toHaveTextContent('回覆更快，另外計費；之後的對話也會沿用');
      const effort = screen.getByRole('menuitem', { name: /思考強度/ });
      expect(effort.compareDocumentPosition(row)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
      expect(row.compareDocumentPosition(styleRow())).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    });

    it('turns on, closes the menu, and says so once the CLI confirms it', async () => {
      const { user } = renderWithProviders(<Picker />);
      await open(user);
      await user.click(fastRow());
      expect(switchFast).toHaveBeenCalledWith(TAB, true);
      await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
      await waitFor(() => expect(announce).toHaveBeenLastCalledWith('快速模式已開啟'));
    });

    it('is checked once on, and turns off from there', async () => {
      setModes({ isFast: true });
      const { user } = renderWithProviders(<Picker />);
      await open(user);
      expect(fastRow()).toBeChecked();
      await user.click(fastRow());
      expect(switchFast).toHaveBeenCalledWith(TAB, false);
      await waitFor(() => expect(announce).toHaveBeenLastCalledWith('快速模式已關閉'));
    });

    it('puts a named bolt on the button while on', async () => {
      renderWithProviders(<Picker />);
      const button = await screen.findByRole('button', { name: /Opus 5\.5/ });
      expect(screen.queryByRole('img', { name: '快速模式' })).toBeNull();
      act(() => setModes({ isFast: true }));
      expect(button).toContainElement(screen.getByRole('img', { name: '快速模式' }));
      expect(button).toHaveAccessibleName(/快速模式/);
    });

    it('waits for the turn to end, and says why', async () => {
      startTurn();
      const { user } = renderWithProviders(<Picker />);
      await open(user);
      expect(fastRow()).toHaveAttribute('aria-disabled', 'true');
      expect(hintOf(fastRow())).toBe(BUSY);
      await user.click(fastRow());
      expect(switchFast).not.toHaveBeenCalled();
    });

    it('goes by what Claude Code says of each model, not by its name', async () => {
      sayFast({ opus: false, sonnet: true });
      const { user } = renderWithProviders(<Picker />);
      await open(user);
      expect(fastRow()).toHaveAttribute('aria-disabled', 'true');
      expect(hintOf(fastRow())).toBe('這個模型不支援快速模式');
      act(() => runOn('claude-sonnet-5-5'));
      expect(fastRow()).not.toHaveAttribute('aria-disabled');
    });

    it('is offered where it did not say, whatever the model is called', async () => {
      runOn('claude-sonnet-5-5');
      const { user } = renderWithProviders(<Picker />);
      await user.click(await screen.findByRole('button', { name: /Sonnet/ }));
      expect(fastRow()).not.toHaveAttribute('aria-disabled');
      expect(hintOf(fastRow())).toBeUndefined();
      await user.click(fastRow());
      expect(switchFast).toHaveBeenCalledWith(TAB, true);
    });

    it('takes no second press while a switch is under way', async () => {
      setModes({ isSwitchingFast: true });
      const { user } = renderWithProviders(<Picker />);
      await open(user);
      expect(fastRow()).toHaveAttribute('aria-disabled', 'true');
    });

    it('while on, keeps the models said not to have it out of reach', async () => {
      setModes({ isFast: true });
      sayFast({ sonnet: false, haiku: false, fable: true, 'claude-sonnet-5': false });
      const { user } = renderWithProviders(<Picker />);
      await open(user);
      for (const name of [/Sonnet 5\.5/, /Haiku 5\.5/]) {
        const row = screen.getByRole('menuitemradio', { name });
        expect(row).toHaveAttribute('aria-disabled', 'true');
        expect(hintOf(row)).toBe('快速模式開啟時不能使用，請先關閉快速模式');
      }
      expect(screen.getByRole('menuitemradio', { name: /Fable 5\.2/ })).not.toHaveAttribute(
        'aria-disabled',
      );
      // Not by its number either.
      fireEvent.keyDown(screen.getByRole('menu'), { key: '2' });
      expect(switchModel).not.toHaveBeenCalled();
      await user.click(screen.getByRole('menuitem', { name: /更多模型/ }));
      expect(await screen.findByRole('menuitemradio', { name: /Sonnet 5$/ })).toHaveAttribute(
        'aria-disabled',
        'true',
      );
      expect(screen.getByRole('menuitemradio', { name: /Opus 4\.8/ })).not.toHaveAttribute(
        'aria-disabled',
      );
    });

    it('shows the CLI’s refusal', async () => {
      vi.mocked(switchFast).mockResolvedValue({
        status: 'failed',
        refusal: 'Fast mode requires usage credits.',
      });
      const { user } = renderWithProviders(<Picker />);
      await open(user);
      await user.click(fastRow());
      expect(await screen.findByText('無法開啟快速模式')).toBeInTheDocument();
      expect(screen.getByText('Fast mode requires usage credits.')).toBeInTheDocument();
      expect(announce).not.toHaveBeenCalled();
    });

    it('says when it could not be turned off', async () => {
      vi.mocked(switchFast).mockResolvedValue({ status: 'failed', refusal: null });
      setModes({ isFast: true });
      const { user } = renderWithProviders(<Picker />);
      await open(user);
      await user.click(fastRow());
      expect(await screen.findByText('無法關閉快速模式')).toBeInTheDocument();
      expect(announce).not.toHaveBeenCalled();
    });

    it('says the CLI has yet to answer, not that it failed', async () => {
      vi.mocked(switchFast).mockResolvedValue({ status: 'unconfirmed' });
      setModes({ isFast: true });
      const { user } = renderWithProviders(<Picker />);
      await open(user);
      await user.click(fastRow());
      expect(await screen.findByText('快速模式尚未確認')).toBeInTheDocument();
      expect(screen.getByText(/稍後可能仍會生效/)).toBeInTheDocument();
      expect(screen.queryByText('無法關閉快速模式')).toBeNull();
    });

    it('says nothing when another switch turned this one away', async () => {
      vi.mocked(switchFast).mockResolvedValue({ status: 'busy' });
      const { user } = renderWithProviders(<Picker />);
      await open(user);
      await user.click(fastRow());
      await waitFor(() => expect(switchFast).toHaveBeenCalled());
      await act(async () => {});
      expect(toastQueue.visibleToasts).toHaveLength(0);
      expect(announce).not.toHaveBeenCalled();
    });
  });

  describe('output style', () => {
    it('shows the style in force on its row, the default by its name here', async () => {
      const { user } = renderWithProviders(<Picker />);
      await open(user);
      expect(styleRow()).toHaveTextContent('預設');
      await user.keyboard('{Escape}');
      await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
      act(() => setModes({ outputStyle: 'Concise' }));
      await open(user);
      expect(styleRow()).toHaveTextContent('Concise');
    });

    it('lists what the CLI offers under its header, the current one checked', async () => {
      setModes({
        outputStyle: 'concise',
        outputStyles: ['default', 'Concise', 'Diagrams first'],
        isStyleListComplete: true,
      });
      const { user } = renderWithProviders(<Picker />);
      const menu = await openStyles(user);
      expect(menu).toHaveTextContent('輸出風格 · 此資料夾');
      const rows = within(menu).getAllByRole('menuitemradio');
      expect(rows.map((row) => row.textContent)).toEqual(['預設', 'Concise', 'Diagrams first']);
      expect(within(menu).getByRole('menuitemradio', { name: 'Concise' })).toBeChecked();
      expect(within(menu).queryByText('在終端機的 /config 選擇…')).toBeNull();
    });

    it('offers the documented styles and the terminal’s /config when the list is not complete', async () => {
      const { user } = renderWithProviders(<Picker />);
      const menu = await openStyles(user);
      const names = within(menu)
        .getAllByRole('menuitemradio')
        .map((row) => row.textContent);
      expect(names).toEqual(['預設', 'Proactive', 'Concise', 'Explanatory', 'Learning']);
      expect(within(menu).getByRole('menuitemradio', { name: '預設' })).toBeChecked();
      await user.click(within(menu).getByRole('menuitem', { name: '在終端機的 /config 選擇…' }));
      await waitFor(() => expect(sendMessage).toHaveBeenCalledWith(TAB, '/config', []));
      await waitFor(() => expect(showChatPane).toHaveBeenCalledWith(TAB, 'terminal'));
      expect(switchOutputStyle).not.toHaveBeenCalled();
    });

    it('switches to a picked style and says when it takes effect', async () => {
      const { user } = renderWithProviders(<Picker />);
      const menu = await openStyles(user);
      await user.click(within(menu).getByRole('menuitemradio', { name: 'Explanatory' }));
      expect(switchOutputStyle).toHaveBeenCalledWith(TAB, 'Explanatory');
      await waitFor(() =>
        expect(announce).toHaveBeenLastCalledWith(
          '輸出風格已改為「Explanatory」，下一則訊息起生效',
        ),
      );
      await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    });

    it('runs nothing for the style already in force', async () => {
      const { user } = renderWithProviders(<Picker />);
      const menu = await openStyles(user);
      await user.click(within(menu).getByRole('menuitemradio', { name: '預設' }));
      await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
      expect(switchOutputStyle).not.toHaveBeenCalled();
    });

    it('shows the CLI’s words when it refuses', async () => {
      vi.mocked(switchOutputStyle).mockResolvedValue({
        status: 'failed',
        refusal: 'Invalid output style: Learning.',
      });
      const { user } = renderWithProviders(<Picker />);
      const menu = await openStyles(user);
      await user.click(within(menu).getByRole('menuitemradio', { name: 'Learning' }));
      expect(await screen.findByText('無法切換輸出風格')).toBeInTheDocument();
      expect(screen.getByText('Invalid output style: Learning.')).toBeInTheDocument();
      expect(announce).not.toHaveBeenCalled();
    });

    it('says when the CLI has not answered', async () => {
      vi.mocked(switchOutputStyle).mockResolvedValue({ status: 'unconfirmed' });
      const { user } = renderWithProviders(<Picker />);
      const menu = await openStyles(user);
      await user.click(within(menu).getByRole('menuitemradio', { name: 'Concise' }));
      expect(await screen.findByText('輸出風格尚未確認')).toBeInTheDocument();
    });

    it.each([
      ['the organization decides it', () => setModes({ isStyleLocked: true }), '由組織的設定決定'],
      ['a turn runs', startTurn, BUSY],
    ])('cannot be changed while %s, and says why', async (_case, arrange, hint) => {
      arrange();
      const { user } = renderWithProviders(<Picker />);
      await open(user);
      expect(styleRow()).toHaveAttribute('aria-disabled', 'true');
      expect(hintOf(styleRow())).toBe(hint);
      await user.click(styleRow());
      expect(screen.getAllByRole('menu')).toHaveLength(1);
    });
  });
});
