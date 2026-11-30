import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { entries } from '@/features/terminal/terminalEntries';
import { reattachTerminal } from '@/features/terminal/terminalRegistry';
import { goalIds } from '@/ipc/mock/teams/samples';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TeamsPage } from './TeamsPage';
import { teamsMock } from './teamsTestKit';

// xterm draws nothing in jsdom: the terminal is a stand-in whose session is watched.
const session = vi.hoisted(() => ({
  write: vi.fn(),
  resize: vi.fn(),
  ack: vi.fn(),
  close: vi.fn(),
  detach: vi.fn(),
  pasteImage: vi.fn(),
  captureClipboardImage: vi.fn(),
}));
vi.mock('@/features/terminal/terminalRegistry', async () => {
  const { entries: held } = await import('@/features/terminal/terminalEntries');
  return {
    mountTerminal: vi.fn(),
    unmountTerminal: vi.fn(),
    configureTerminal: vi.fn(),
    fitTerminal: vi.fn(),
    focusTerminal: vi.fn(),
    terminalSizeOf: vi.fn(() => ({ cols: 90, rows: 30 })),
    readTerminalTail: vi.fn(() => ''),
    inputTerminal: vi.fn(),
    disposeTerminal: vi.fn((key: string) => held.delete(key)),
    reattachTerminal: vi.fn(async (key: string) => {
      held.set(key, { session } as never);
    }),
  };
});

/** 桌面版捲動卡頓: its lead's conversation, and the host its terminal runs in. */
const HOST = 'lead-host-0000a002';

let dispose: (() => void) | null = null;
beforeEach(() => vi.clearAllMocks());
afterEach(() => {
  dispose?.();
  dispose = null;
  entries.clear();
});

function open({ menuMinutesAgo }: { menuMinutesAgo?: number } = {}) {
  const { connection, teams } = teamsMock();
  dispose = connection.dispose;
  if (menuMinutesAgo !== undefined) teams.holdLeadInMenu(goalIds.scroll, menuMinutesAgo);
  const rendered = renderWithProviders(<TeamsPage />, {
    path: `/team?goal=${goalIds.scroll}`,
    route: '/team',
    connection,
  });
  return { ...rendered, teams };
}

async function panel() {
  return screen.findByRole('region', { name: '監工主對話：桌面版捲動卡頓' });
}

describe('監工’s terminal on the 協作 page', () => {
  it('opens from the conversation’s own “see it in the terminal”, and lets go without ending it', async () => {
    const { user } = open({ menuMinutesAgo: 0 });
    const talk = await panel();
    // The `/mcp` 監工 told the person to type drew in the terminal.
    const row = await within(talk).findByText(/\/mcp 的結果顯示在終端機/);
    await user.click(within(row).getByRole('button', { name: '到終端機看' }));
    const sheet = await screen.findByRole('dialog', { name: '「桌面版捲動卡頓」的監工終端機' });
    expect(within(sheet).getByRole('heading', { name: '監工的終端機' })).toBeVisible();
    expect(vi.mocked(reattachTerminal)).toHaveBeenCalledWith(
      `lead-terminal-${goalIds.scroll}`,
      expect.objectContaining({ instance: expect.any(String) }),
      HOST,
    );
    expect(await within(sheet).findByText('即時')).toBeVisible();

    await user.click(within(sheet).getByRole('button', { name: /回到對話/ }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    // The daemon runs 監工: the window only stops watching.
    expect(session.detach).toHaveBeenCalledTimes(1);
    expect(session.close).not.toHaveBeenCalled();
  });

  it('closes a menu that turned a message away, then sends that message again', async () => {
    const { user, teams } = open({ menuMinutesAgo: 0 });
    const talk = await panel();
    const alert = await within(talk).findByRole('alert');
    expect(alert).toHaveTextContent('終端機裡開著一個 Claude Code 選單');
    expect(alert).toHaveTextContent('訊息會自動重新傳送');
    expect(teams.isLeadTerminalHeld(goalIds.scroll)).toBe(true);
    // Not long enough yet for the goal to say it is stuck.
    expect(within(talk).queryByText(/停在一個選單上/)).toBeNull();

    await user.click(within(alert).getByRole('button', { name: '關閉終端機裡的選單' }));
    await waitFor(() => expect(teams.isLeadTerminalHeld(goalIds.scroll)).toBe(false));
    expect(within(talk).queryByRole('button', { name: '關閉終端機裡的選單' })).toBeNull();
    // What waited goes in by itself, and 監工 answers it.
    expect(
      await within(talk).findByText(/收到「好了，接著做吧」/, {}, { timeout: 6000 }),
    ).toBeVisible();
  }, 15000);

  it('says over the box, and in the goals, when a menu has held the terminal for minutes', async () => {
    const { user } = open({ menuMinutesAgo: 4 });
    const talk = await panel();
    const notice = await within(talk).findByText('Personal 的終端機停在一個選單上');
    const banner = notice.closest('[role="status"]') as HTMLElement;
    expect(banner).toHaveTextContent('你的訊息和任務進度都送不進去');
    const goals = screen.getByRole('navigation', { name: '目標' });
    expect(await within(goals).findByText('終端機停在選單上 · 需要你處理')).toBeVisible();

    await user.click(within(banner).getByRole('button', { name: '到終端機看' }));
    expect(
      await screen.findByRole('dialog', { name: '「桌面版捲動卡頓」的監工終端機' }),
    ).toBeVisible();
  });
});

describe('a slash command typed to 監工', () => {
  it('opens the app’s own MCP panel for `/mcp`, and nothing goes into the terminal', async () => {
    const { user, teams } = open();
    const talk = await panel();
    const box = await within(talk).findByRole('textbox', { name: '跟監工說話' });
    await user.type(box, '/mcp{Enter}');
    const usage = await screen.findByRole('dialog', { name: '用量' });
    expect(await within(usage).findByText('figma')).toBeVisible();
    expect(box).toHaveValue('');
    expect(teams.isLeadTerminalHeld(goalIds.scroll)).toBe(false);
    expect(within(talk).queryByText(/\/mcp 的結果顯示在終端機/)).toBeNull();
  });
});

describe('a question 監工 asks (AskUserQuestion)', () => {
  it('shows its card over the box, and the answer goes to 監工', async () => {
    const { user } = open();
    const talk = await panel();
    const box = await within(talk).findByRole('textbox', { name: '跟監工說話' });
    await user.type(box, '對我問詢一下，測試一下 ask{Enter}');
    const card = await within(talk).findByRole(
      'region',
      { name: 'Claude 的問題' },
      { timeout: 3000 },
    );
    expect(within(card).getByText('測試要先跑哪一邊？')).toBeVisible();
    await user.click(within(card).getByRole('radio', { name: /macOS/ }));
    await user.click(within(card).getByRole('button', { name: '送出' }));
    expect(await within(talk).findByText(/好，先跑 macOS/, {}, { timeout: 6000 })).toBeVisible();
    await waitFor(() =>
      expect(within(talk).queryByRole('region', { name: 'Claude 的問題' })).toBeNull(),
    );
  }, 15000);
});
