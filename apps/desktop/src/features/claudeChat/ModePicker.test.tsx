import { act, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { patchChat, showChat } from './chatTestKit';
import { cycleMode, ModePicker } from './ModePicker';
import { pickMode, switchMode } from './modeControl';
import type { BackgroundTask } from './tasks/taskModel';

vi.mock('./modeControl', () => ({
  keepOnceUsed: vi.fn(),
  pickMode: vi.fn(async () => 'done'),
  switchMode: vi.fn(async () => 'done'),
}));

const TAB = 'tab-modes';
const SERVER = { id: 't1', kind: 'shell', state: 'running', isBackground: true } as BackgroundTask;
const ENDED = { ...SERVER, id: 't2', state: 'done' } as BackgroundTask;

function Picker({ startsOpen }: { startsOpen: boolean }) {
  const [isOpen, setIsOpen] = useState(startsOpen);
  return <ModePicker tabId={TAB} isOpen={isOpen} onOpenChange={setIsOpen} />;
}

const picker = (startsOpen = false) => renderWithProviders(<Picker startsOpen={startsOpen} />);
const leaving = () => screen.findByRole('alertdialog', { name: '要離開完整訪問權限嗎？' });

beforeEach(() => {
  vi.clearAllMocks();
  showChat(TAB, { mode: 'bypass', tasks: [SERVER, ENDED] });
});

describe('leaving full access while background tasks run', () => {
  it('asks first when Shift+Tab does it, and goes on only once that is confirmed', async () => {
    const { user } = picker();
    await screen.findByRole('button', { name: '完整訪問權限' });
    await act(async () => expect(await cycleMode(TAB)).toBeNull());
    const dialog = await leaving();
    expect(dialog).toHaveTextContent('1 個背景任務會停止');
    expect(switchMode).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: '停止任務並切換' }));
    expect(switchMode).toHaveBeenCalledExactlyOnceWith(TAB, 'default');
    expect(pickMode).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
  });

  it('asks first when it is picked from the menu, and changes nothing on cancel', async () => {
    const { user } = picker(true);
    await user.click(await screen.findByRole('menuitemradio', { name: /^規劃模式/ }));
    await user.click(within(await leaving()).getByRole('button', { name: '取消' }));
    expect(pickMode).not.toHaveBeenCalled();
    expect(switchMode).not.toHaveBeenCalled();
  });

  it('lets the question go with its tab: back on screen, it is not asked again', async () => {
    const { unmount } = picker();
    await screen.findByRole('button', { name: '完整訪問權限' });
    await act(async () => void (await cycleMode(TAB)));
    await leaving();
    unmount();
    picker();
    await screen.findByRole('button', { name: '完整訪問權限' });
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(switchMode).not.toHaveBeenCalled();
  });

  it('asks nothing with none running, or while the switch would be refused', async () => {
    picker();
    await act(async () => {
      patchChat(TAB, { tasks: [ENDED] });
      await cycleMode(TAB);
      patchChat(TAB, { tasks: [SERVER], isRunning: true });
      await cycleMode(TAB);
    });
    expect(switchMode).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });
});

it('says before full access is given that the tasks running now will stop', async () => {
  showChat(TAB, { mode: 'default', tasks: [SERVER] });
  const { user } = picker(true);
  await user.click(await screen.findByRole('menuitemradio', { name: /^完整訪問權限/ }));
  const dialog = await screen.findByRole('alertdialog');
  expect(dialog).toHaveTextContent('1 個背景任務會停止');
  await user.click(within(dialog).getByRole('button', { name: '開啟完整訪問權限' }));
  expect(pickMode).toHaveBeenCalledExactlyOnceWith(TAB, 'bypass');
});

describe('while Claude refuses what was not allowed beforehand', () => {
  beforeEach(() => showChat(TAB, { mode: 'dontAsk', tasks: [] }));

  it('says that it does not ask, and lists the mode only until the tab is in another', async () => {
    const { user } = picker();
    const button = await screen.findByRole('button', { name: '不詢問' });
    expect(button).not.toHaveAttribute('data-danger');
    await user.click(button);
    const own = await screen.findByRole('menuitemradio', { name: /^不詢問/ });
    expect(own).toHaveAttribute('aria-checked', 'true');
    expect(screen.getAllByRole('menuitemradio')).toHaveLength(6);
    expect(screen.getAllByRole('menuitemradio')[0]).toBe(own);
    await user.click(own);
    expect(pickMode).not.toHaveBeenCalled();

    act(() => patchChat(TAB, { mode: 'default' }));
    await user.click(await screen.findByRole('button', { name: '手動核准' }));
    expect(await screen.findAllByRole('menuitemradio')).toHaveLength(5);
    expect(screen.queryByRole('menuitemradio', { name: /^不詢問/ })).toBeNull();
  });

  it('goes to manual approval with Shift+Tab', async () => {
    expect(await cycleMode(TAB)).toBeNull();
    expect(switchMode).toHaveBeenCalledExactlyOnceWith(TAB, 'default');
  });
});
