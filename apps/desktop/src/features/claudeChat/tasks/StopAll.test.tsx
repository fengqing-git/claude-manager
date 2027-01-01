// The one stop for all that Antigravity left running once its turn was over, which the panel has
// where the message box offers none.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { DesktopTask } from '@/gen/proto';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { isBusy } from '../chatModel';
import { useChatStore } from '../chatStore';
import { SendControls } from '../SendControls';
import { ReadOnlyContext } from '../stopped/readOnly';
import { closeAgentTabs, openAgentTab } from '../viewer/agentTabKit';
import { TasksPanel } from './TasksPanel';
import { updateTasksPanel } from './tasksPanelStore';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const task = (id: string, over: Partial<DesktopTask> = {}): DesktopTask => ({
  id,
  kind: 'shell',
  title: `npm run ${id}`,
  detail: '',
  command: `npm run ${id}`,
  state: 'running',
  isBackground: true,
  startedAt: '2026-12-31T08:00:00Z',
  cliId: `call-${id}`,
  steps: [],
  stepCount: 0,
  summary: '',
  result: '',
  isHandedBack: false,
  ...over,
});
const over = { state: 'stopped', endedAt: '2026-12-31T08:01:00Z' } as const;
const TASKS = [task('dev'), task('watch'), task('look', { kind: 'agent', command: '' })];

/** The end of the message box, whose stop is a turn's. */
function Box({ tabId }: { tabId: string }) {
  const isWorking = useChatStore((state) => isBusy(state.chats[tabId]));
  const none = { hasDraft: false, waiting: 0, isFull: false, canSend: false, onSend: () => {} };
  return <SendControls tabId={tabId} isWorking={isWorking} {...none} />;
}

async function open(provider: Provider, { isReadOnly = false, tasks = TASKS } = {}) {
  const tab = await openAgentTab(provider);
  tab.shows({ tasks });
  updateTasksPanel(tab.id, (was) => ({ ...was, isOpen: true }));
  const { user } = renderWithProviders(
    <ReadOnlyContext value={isReadOnly}>
      <TasksPanel tabId={tab.id} onClosed={() => {}} />
      <Box tabId={tab.id} />
    </ReadOnlyContext>,
  );
  await screen.findByRole('heading', { name: '背景任務' });
  return { tab, user };
}

const stopAll = () => screen.queryByRole('button', { name: '全部停止' });

afterEach(() => {
  closeAgentTabs();
  vi.useRealTimers();
});

describe('the stop for all in the background', () => {
  it('stops everything with the conversation’s own stop, and says that it is all of it', async () => {
    const { tab, user } = await open('antigravity');
    const button = await screen.findByRole('button', { name: '全部停止' });
    act(() => button.focus());
    await waitFor(() => expect(button).toHaveAccessibleDescription(/一起停下，不能只停一個/));
    await user.click(button);
    await user.click(button);
    expect(tab.sent()).toEqual([{ kind: 'stop' }]);
    expect(button).toHaveTextContent('正在停止…');

    tab.shows({ tasks: TASKS.map((each) => ({ ...each, ...over })) });
    expect(button).not.toBeInTheDocument();
    expect(screen.getByRole('heading', { name: '背景任務' })).toHaveFocus();
  });

  it('is there only while no turn runs, whose own stop does it then', async () => {
    const { tab } = await open('antigravity');
    expect(stopAll()).toBeVisible();
    expect(screen.queryByRole('button', { name: '停止' })).toBeNull();
    const turnIs = (state: 'replying' | 'idle') =>
      tab.says((log) => log.setStatus({ state, isLive: true, turnTokens: 0 }));
    turnIs('replying');
    expect(stopAll()).toBeNull();
    expect(screen.getByRole('button', { name: '停止' })).toBeVisible();
    turnIs('idle');
    expect(stopAll()).toBeVisible();
    expect(screen.queryByRole('button', { name: '停止' })).toBeNull();
  });

  it('can be asked for again when nothing came of it', async () => {
    const { tab, user } = await open('antigravity');
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await user.click(await screen.findByRole('button', { name: '全部停止' }));
    expect(stopAll()).toBeNull();
    await act(() => vi.advanceTimersByTimeAsync(20_000));
    await user.click(screen.getByRole('button', { name: '全部停止' }));
    expect(tab.sent()).toHaveLength(2);
  });

  it('is not there with nothing running', async () => {
    await open('antigravity', { tasks: [task('dev', over)] });
    expect(stopAll()).toBeNull();
  });

  it('is not there where the conversation is only read', async () => {
    await open('antigravity', { isReadOnly: true });
    expect(screen.getAllByRole('listitem')).toHaveLength(3);
    expect(stopAll()).toBeNull();
  });

  it.each(['claude', 'codex'] as const)('leaves %s the stop of each task', async (provider) => {
    await open(provider);
    expect(stopAll()).toBeNull();
    const rows = screen.getAllByRole('listitem');
    for (const row of rows) {
      expect(within(row).getByRole('button', { name: /^停止「/ })).toBeVisible();
    }
  });
});
