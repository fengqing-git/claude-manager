import { act, renderHook, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { shellWith } from '@/features/accounts/startChoice/startChoiceTestKit';
import { registerMessageBox } from '@/features/claudeChat/kit/messageBox';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { apiError } from '@/ipc/errors';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { MoveStrip } from './MoveStrip';
import { dismissMove, startMove } from './moveFlow';
import { dropMove, isStripShown, type MoveStep, moveKey, showMove } from './moves';
import {
  fakeShell,
  holdingTab,
  refusal,
  resetMoves,
  SESSION,
  subject as sample,
  toolsFor,
} from './moveTestKit';
import { useIsSlow } from './useIsSlow';

const work = sampleInstance('work');
const subject = { ...sample, instance: ids.work, slot: work.instance.slot };

function strip(step: MoveStep | null, tabId: string | null = null) {
  if (step) showMove(subject, step);
  const shell = shellWith();
  const tab = tabId === null ? null : (useTerminalStore.getState().tabs[tabId] as TerminalTab);
  const rendered = renderWithProviders(<MoveStrip view={work} tab={tab} />, {
    connection: shell.connection,
  });
  return { ...shell, ...rendered };
}

function ended(): string {
  const id = holdingTab();
  useTerminalStore.getState().updateTab(id, { phase: 'exited', exitCode: 0 });
  return id;
}

afterEach(() => {
  dismissMove(moveKey(ids.work, SESSION));
  resetMoves();
});

describe('a conversation on its way to Claude Desktop', () => {
  it('says what it waits for and which one it is, and can stay here', async () => {
    const { user, unmount } = strip({ kind: 'waiting', work: 'working' });
    expect(await screen.findByRole('status')).toHaveTextContent('等這一輪做完，就在桌面版繼續');
    expect(screen.getByText('首頁載入速度')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(screen.queryByText('等這一輪做完，就在桌面版繼續')).toBeNull();
    unmount();
  });

  it('hands the keyboard back to the message box once its button is gone', async () => {
    const tab = holdingTab({ pane: 'chat' });
    const box = document.body.appendChild(document.createElement('textarea'));
    const forget = registerMessageBox(tab, box);
    const { user, unmount } = strip({ kind: 'waiting', work: 'working' }, tab);
    await user.click(await screen.findByRole('button', { name: '取消' }));
    expect(box).toHaveFocus();
    forget();
    box.remove();
    unmount();
  });

  it('goes at once when the person will not wait', async () => {
    const { tools, asked } = toolsFor(
      fakeShell('running'),
      [refusal.atWork, 'opened'],
      () => 'wait',
    );
    const done = startMove(tools, subject);
    const { user, unmount } = strip(null);
    await user.click(await screen.findByRole('button', { name: '現在就過去' }));
    await done;
    expect(asked.map(({ stop }) => stop)).toEqual([false, true]);
    unmount();
  });

  it('shows how far Claude Desktop is on its way up', async () => {
    const { send, unmount } = strip({ kind: 'opening' });
    expect(await screen.findByText('正在開啟桌面版…')).toBeInTheDocument();
    await send({ instance: ids.work, phase: 'installing', received: 60_000_000 });
    expect(screen.getByRole('status')).toHaveTextContent('正在安裝桌面版');
    unmount();
  });

  it('names it only where another one is on screen', async () => {
    const { unmount } = strip({ kind: 'opening' }, holdingTab());
    expect(await screen.findByText('正在開啟桌面版…')).toBeInTheDocument();
    expect(screen.queryByText('首頁載入速度')).toBeNull();
    unmount();
  });

  it('cannot be called back once it is handed over', async () => {
    const { unmount } = strip({ kind: 'handing' });
    expect(await screen.findByText('正在交給桌面版…')).toBeInTheDocument();
    expect(screen.queryByRole('button')).toBeNull();
    unmount();
  });

  it('leaves that to its tab when the tab is on screen', async () => {
    const { unmount } = strip({ kind: 'handing' }, ended());
    await waitFor(() => expect(isStripShown(ids.work)).toBe(true));
    expect(screen.queryByText('正在交給桌面版…')).toBeNull();
    unmount();
    expect(isStripShown(ids.work)).toBe(false);
  });

  it('shows in its own account only', async () => {
    showMove({ ...subject, instance: ids.personal }, { kind: 'opening' });
    const { unmount } = strip(null);
    await waitFor(() => expect(isStripShown(ids.work)).toBe(true));
    expect(screen.queryByText('正在開啟桌面版…')).toBeNull();
    dropMove(moveKey(ids.personal, SESSION));
    unmount();
  });
});

describe('a conversation Claude Desktop did not take', () => {
  it('says what to do about it, and goes again', async () => {
    const { user, calls, unmount } = strip({
      kind: 'failed',
      problem: { kind: 'answer', answer: 'notSignedIn' },
    });
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('桌面版連不上網路，或還沒有登入');
    expect(alert).toHaveTextContent(
      '請在桌面版確認網路正常、已經登入，再重試一次。這段對話還在這裡。',
    );
    await user.click(within(alert).getByRole('button', { name: '重試' }));
    await waitFor(() =>
      expect(calls('conversations.continueInDesktop')).toEqual([
        ['conversations.continueInDesktop', { instance: ids.work, session: SESSION, stop: false }],
      ]),
    );
    unmount();
  });

  it('goes from the screen once the person read it', async () => {
    const { user, unmount } = strip({
      kind: 'failed',
      problem: { kind: 'answer', answer: 'declined' },
    });
    const alert = await screen.findByRole('alert');
    expect(within(alert).queryByRole('button', { name: '重試' })).toBeNull();
    await user.click(within(alert).getByRole('button', { name: '關閉' }));
    expect(screen.queryByRole('alert')).toBeNull();
    unmount();
  });

  it('explains an error of the catalog’s under what it kept from happening', async () => {
    const error = apiError('internal', 'apt-get install claude-desktop exited with status 100');
    const { unmount } = strip({ kind: 'failed', problem: { kind: 'opening', error } });
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('桌面版沒能開啟，這段對話還在這裡');
    expect(within(alert).getByRole('button', { name: '重試' })).toHaveAttribute(
      'data-variant',
      'primary',
    );
    unmount();
  });
});

describe('a hand-over that takes long', () => {
  it('is slow after a while, and not from the start the next time', () => {
    vi.useFakeTimers();
    const { result, rerender } = renderHook(({ isHanding }) => useIsSlow(isHanding), {
      initialProps: { isHanding: true },
    });
    act(() => void vi.advanceTimersByTime(5900));
    expect(result.current).toBe(false);
    act(() => void vi.advanceTimersByTime(200));
    expect(result.current).toBe(true);
    rerender({ isHanding: false });
    expect(result.current).toBe(false);
    rerender({ isHanding: true });
    expect(result.current).toBe(false);
    vi.useRealTimers();
  });
});
