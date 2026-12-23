import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { patchChat } from '@/features/claudeChat/chatTestKit';
import { chatKey, useRunningTasksStore } from '@/features/sidebar/useDaemonRunningTasks';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { apiError, DaemonError } from '@/ipc/errors';
import type { DesktopRunningTask } from '@/ipc/types';
import { dismissMove, moveNow, startMove } from './moveFlow';
import { stripShown } from './moves';
import {
  fakeShell,
  holdingTab,
  laterReply,
  NOTHING_MORE,
  refusal,
  resetMoves,
  SESSION,
  SUBJECT_KEY,
  shownStep,
  subject,
  toolsFor,
} from './moveTestKit';

const pass = (ms = 0) => vi.advanceTimersByTimeAsync(ms);
const asks = (stop: boolean) => ({ instance: 'work', session: SESSION, stop });
const wentAway = { kind: 'failed', problem: { kind: 'answer', answer: 'closed' } };

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(async () => {
  resetMoves();
  useRunningTasksStore.setState({ chats: {} });
  await pass();
  vi.useRealTimers();
});

describe('a conversation nothing works on', () => {
  it('goes at once to a Claude Desktop that is open, also when it is open there already', async () => {
    const shell = fakeShell('running');
    const { tools, call } = toolsFor(shell, ['opened']);
    await startMove(tools, subject);
    expect(call).toHaveBeenCalledExactlyOnceWith('conversations.continueInDesktop', asks(false));
    expect(tools.went).toHaveBeenCalledExactlyOnceWith(subject);
    expect(shell.bridge.open).not.toHaveBeenCalled();
    expect(tools.ask).not.toHaveBeenCalled();
    expect(shownStep()).toBeUndefined();
  });

  it('shows that it is being handed over only when that takes a moment', async () => {
    const { reply, give } = laterReply();
    const { tools } = toolsFor(fakeShell('running'), [reply]);
    const done = startMove(tools, subject);
    await pass(250);
    expect(shownStep()).toBeUndefined();
    await pass(100);
    expect(shownStep()).toEqual({ kind: 'handing' });
    give('opened');
    await done;
    expect(shownStep()).toBeUndefined();
  });

  it('shows it at once when its tab here ends', async () => {
    const tab = holdingTab();
    const { reply, give } = laterReply();
    const { tools } = toolsFor(fakeShell('running'), [reply]);
    const done = startMove(tools, subject);
    await pass();
    useTerminalStore.getState().updateTab(tab, { phase: 'exited', exitCode: 0 });
    expect(shownStep()).toEqual({ kind: 'handing' });
    give('opened');
    await done;
  });

  it('keeps that on screen until the tab says where the conversation is', async () => {
    const { reply, give } = laterReply();
    const { tools } = toolsFor(fakeShell('running'), [reply]);
    let say = () => {};
    tools.went.mockImplementation(
      () =>
        new Promise<void>((resolve) => {
          say = resolve;
        }),
    );
    const done = startMove(tools, subject);
    await pass(500);
    give('opened');
    await pass();
    expect(tools.went).toHaveBeenCalledOnce();
    expect(shownStep()).toEqual({ kind: 'handing' });
    say();
    await done;
    expect(shownStep()).toBeUndefined();
  });

  it('is handed over once, however often it is pressed', async () => {
    const { reply, give } = laterReply();
    const { tools, call } = toolsFor(fakeShell('running'), [reply]);
    const first = startMove(tools, subject);
    await startMove(tools, subject);
    give('opened');
    await first;
    expect(call).toHaveBeenCalledOnce();
    expect(tools.went).toHaveBeenCalledOnce();
  });

  it('goes afresh when it is pressed again after a cancel', async () => {
    const { reply, give } = laterReply();
    const { tools, asked } = toolsFor(fakeShell('running'), [reply, 'opened']);
    const cancelled = startMove(tools, subject);
    await pass(500);
    dismissMove(SUBJECT_KEY);
    await startMove(tools, subject);
    expect(asked).toHaveLength(2);
    // What the first one was told is no news any more.
    give('notSignedIn');
    await cancelled;
    expect(tools.went).toHaveBeenCalledOnce();
    expect(tools.report).not.toHaveBeenCalled();
    expect(shownStep()).toBeUndefined();
  });

  it('says that it went also when the cancel came too late', async () => {
    const { reply, give } = laterReply();
    const { tools } = toolsFor(fakeShell('running'), [reply]);
    const done = startMove(tools, subject);
    await pass(500);
    dismissMove(SUBJECT_KEY);
    give('opened');
    await done;
    expect(tools.went).toHaveBeenCalledExactlyOnceWith(subject);
    expect(shownStep()).toBeUndefined();
  });
});

describe('a Claude Desktop that is not open', () => {
  it('is opened first, and handed the conversation once its windows are up', async () => {
    const shell = fakeShell();
    const { tools, asked } = toolsFor(shell, [refusal.desktopClosed, 'opened']);
    const done = startMove(tools, subject);
    await pass();
    expect(shell.bridge.open).toHaveBeenCalledExactlyOnceWith('work');
    expect(shownStep()).toEqual({ kind: 'opening' });
    shell.send('opening');
    await pass(5000);
    expect(asked).toHaveLength(1);
    shell.send('running');
    await done;
    expect(asked).toEqual([asks(false), asks(false)]);
    expect(tools.went).toHaveBeenCalledOnce();
  });

  it('is installed first, in an account that is started for it', async () => {
    const shell = fakeShell();
    const { tools } = toolsFor(shell, [refusal.accountStopped, 'opened']);
    const done = startMove(tools, subject);
    await pass();
    for (const phase of ['starting', 'installing', 'opening'] as const) {
      shell.send(phase);
      await pass(1000);
      expect(shownStep()).toEqual({ kind: 'opening' });
    }
    shell.send('running');
    await done;
    expect(shell.bridge.open).toHaveBeenCalledOnce();
    expect(tools.went).toHaveBeenCalledOnce();
  });

  it('is waited for when it is on its way up already', async () => {
    const shell = fakeShell('installing');
    const { tools } = toolsFor(shell, [refusal.desktopClosed, 'opened']);
    const done = startMove(tools, subject);
    await pass(1000);
    expect(shell.bridge.open).not.toHaveBeenCalled();
    shell.send('running');
    await done;
    expect(tools.went).toHaveBeenCalledOnce();
  });

  it('is opened again as soon as the last one finished closing', async () => {
    const shell = fakeShell();
    const closing = new DaemonError(apiError('busy', 'Claude Desktop is still closing'));
    shell.bridge.open.mockRejectedValueOnce(closing).mockRejectedValueOnce(closing);
    const { tools } = toolsFor(shell, [refusal.desktopClosed, 'opened']);
    const done = startMove(tools, subject);
    await pass(3000);
    expect(shell.bridge.open).toHaveBeenCalledTimes(3);
    expect(shownStep()).toEqual({ kind: 'opening' });
    shell.send('running');
    await done;
    expect(tools.went).toHaveBeenCalledOnce();
  });

  it('is asked for again when one on its way out took the call', async () => {
    const shell = fakeShell();
    const { tools } = toolsFor(shell, [refusal.desktopClosed, 'opened']);
    const done = startMove(tools, subject);
    await pass();
    shell.send('closed');
    await pass(1500);
    expect(shell.bridge.open).toHaveBeenCalledTimes(2);
    shell.send('starting');
    await pass(5000);
    expect(shell.bridge.open).toHaveBeenCalledTimes(2);
    shell.send('running');
    await done;
    expect(tools.went).toHaveBeenCalledOnce();
  });

  it('that never says how it goes is not waited for forever', async () => {
    const { tools } = toolsFor(fakeShell(), [refusal.desktopClosed]);
    const done = startMove(tools, subject);
    await pass(35_000);
    await done;
    expect(shownStep()).toEqual(wentAway);
  });

  it('that will not open leaves the conversation here, and says why once', async () => {
    const shell = fakeShell();
    const { tools, asked } = toolsFor(shell, [refusal.desktopClosed]);
    const done = startMove(tools, subject);
    await pass();
    const error = apiError('internal', 'apt-get install claude-desktop exited with status 100');
    shell.send('installing');
    shell.send('failed', error);
    await done;
    expect(shownStep()).toEqual({ kind: 'failed', problem: { kind: 'opening', error } });
    // The account's row would say the same a second time.
    expect(shell.statuses.get('work')).toBeNull();
    expect(asked).toHaveLength(1);
    expect(tools.went).not.toHaveBeenCalled();
  });

  it('that the person closes meanwhile does not get it', async () => {
    const shell = fakeShell();
    const { tools } = toolsFor(shell, [refusal.desktopClosed]);
    const done = startMove(tools, subject);
    await pass();
    shell.send('opening');
    shell.send('closed');
    await done;
    expect(shownStep()).toEqual(wentAway);
  });

  it('is not opened over and over when it never stays', async () => {
    const shell = fakeShell();
    const { tools } = toolsFor(shell, [refusal.desktopClosed]);
    const done = startMove(tools, subject);
    await pass();
    shell.send('running');
    await pass(1500);
    shell.send('closed');
    shell.send('running');
    await done;
    expect(shownStep()).toEqual(wentAway);
    expect(tools.went).not.toHaveBeenCalled();
  });

  it('that another Claude Manager shows is asked about by the app, and may stay there', async () => {
    const elsewhere = apiError('busy', 'Claude Desktop is already open for this account', {
      reason: 'open_elsewhere',
    });
    const shell = fakeShell();
    shell.bridge.open.mockRejectedValueOnce(new DaemonError(elsewhere));
    const { tools, asked } = toolsFor(shell, [refusal.desktopClosed]);
    const done = startMove(tools, subject);
    await pass();
    shell.send('failed', elsewhere);
    await pass(5000);
    expect(shownStep()).toEqual({ kind: 'opening' });
    // The person left it there: the shell says it is closed here.
    shell.send('closed');
    await done;
    expect(shownStep()).toBeUndefined();
    expect(tools.report).not.toHaveBeenCalled();
    expect(asked).toHaveLength(1);
  });

  it('that is taken over from another Claude Manager gets it', async () => {
    const elsewhere = apiError('busy', 'Claude Desktop is already open for this account', {
      reason: 'open_elsewhere',
    });
    const shell = fakeShell();
    const { tools } = toolsFor(shell, [refusal.desktopClosed, 'opened']);
    const done = startMove(tools, subject);
    await pass();
    shell.send('failed', elsewhere);
    shell.send('opening');
    shell.send('running');
    await done;
    expect(tools.went).toHaveBeenCalledOnce();
  });

  it('is given up on when the person cancels', async () => {
    const shell = fakeShell();
    const { tools, asked } = toolsFor(shell, [refusal.desktopClosed, 'opened']);
    const done = startMove(tools, subject);
    await pass();
    dismissMove(SUBJECT_KEY);
    expect(shownStep()).toBeUndefined();
    await done;
    shell.send('running');
    await pass(5000);
    expect(asked).toHaveLength(1);
    expect(tools.went).not.toHaveBeenCalled();
  });
});

describe('a conversation still at work', () => {
  it('goes once its turn is done, when the person waits for that', async () => {
    const tab = holdingTab({ isRunning: true });
    const { tools, asked } = toolsFor(
      fakeShell('running'),
      [refusal.atWork, 'opened'],
      () => 'wait',
    );
    const done = startMove(tools, subject);
    await pass();
    expect(tools.ask).toHaveBeenCalledExactlyOnceWith({ ...NOTHING_MORE, kind: 'working' });
    expect(shownStep()).toEqual({ kind: 'waiting', work: 'working' });
    await pass(15_000);
    // The daemon isn't asked every time the turn is looked at.
    expect(asked).toHaveLength(1);
    patchChat(tab, { isRunning: false });
    await pass(1000);
    await done;
    expect(asked).toEqual([asks(false), asks(false)]);
    expect(tools.went).toHaveBeenCalledOnce();
  });

  it('says what it waits for as that changes', async () => {
    const tab = holdingTab({ isRunning: true });
    const { tools } = toolsFor(fakeShell('running'), [refusal.atWork], () => 'wait');
    void startMove(tools, subject);
    await pass();
    patchChat(tab, { attention: { reason: 'question', message: '' } });
    await pass(1000);
    expect(shownStep()).toEqual({ kind: 'waiting', work: 'waiting' });
  });

  it('is asked about again now and then where nothing here shows its work', async () => {
    const { tools, asked } = toolsFor(
      fakeShell('running'),
      [refusal.atWork, refusal.atWork, 'opened'],
      () => 'wait',
    );
    const done = startMove(tools, subject);
    await pass();
    expect(tools.ask).toHaveBeenCalledExactlyOnceWith({ ...NOTHING_MORE, kind: 'busy' });
    expect(shownStep()).toEqual({ kind: 'waiting', work: 'busy' });
    await pass(4000);
    expect(asked).toHaveLength(2);
    expect(shownStep()).toEqual({ kind: 'waiting', work: 'busy' });
    await pass(4000);
    await done;
    expect(asked).toEqual([asks(false), asks(false), asks(false)]);
    // Asked of the person once only.
    expect(tools.ask).toHaveBeenCalledOnce();
  });

  it('goes once the daemon says it is done, though its tasks still show here', async () => {
    // They are no longer kept up to date once the person looks at another account.
    const running = [{ id: 'a' }] as unknown as DesktopRunningTask[];
    useRunningTasksStore.setState({ chats: { [chatKey('work', SESSION)]: running } });
    const { reply, give } = laterReply();
    const { tools, asked } = toolsFor(
      fakeShell('running'),
      [refusal.atWork, refusal.atWork, reply],
      () => 'wait',
    );
    const done = startMove(tools, subject);
    await pass(20_000);
    expect(asked).toHaveLength(2);
    expect(shownStep()).toEqual({ kind: 'waiting', work: 'tasks' });
    await pass(30_000);
    expect(asked).toHaveLength(3);
    // However long that takes: it may only be told to wait on.
    expect(shownStep()).toEqual({ kind: 'waiting', work: 'tasks' });
    give('opened');
    await done;
    expect(asked).toEqual([asks(false), asks(false), asks(false)]);
    expect(tools.went).toHaveBeenCalledOnce();
  });

  it('stops and goes at once when the person says so', async () => {
    holdingTab({ isRunning: true });
    const { tools, asked } = toolsFor(
      fakeShell('running'),
      [refusal.atWork, 'opened'],
      () => 'stop',
    );
    await startMove(tools, subject);
    expect(asked).toEqual([asks(false), asks(true)]);
    expect(tools.went).toHaveBeenCalledOnce();
  });

  it('stays as it is when the person changes their mind', async () => {
    holdingTab({ isRunning: true });
    const { tools, asked } = toolsFor(fakeShell('running'), [refusal.atWork], () => null);
    await startMove(tools, subject);
    expect(asked).toEqual([asks(false)]);
    expect(shownStep()).toBeUndefined();
    expect(tools.went).not.toHaveBeenCalled();
    expect(tools.report).not.toHaveBeenCalled();
  });

  it('goes at once when the person will not wait any longer', async () => {
    holdingTab({ isRunning: true });
    const { tools, asked } = toolsFor(
      fakeShell('running'),
      [refusal.atWork, 'opened'],
      () => 'wait',
    );
    const done = startMove(tools, subject);
    await pass(2500);
    moveNow(SUBJECT_KEY);
    await done;
    expect(asked).toEqual([asks(false), asks(true)]);
  });

  it.each([
    ['is cut off without another word by a Claude Desktop that opened soon', 40_000, true],
    ['is not cut off any more once Claude Desktop took minutes to install', 120_000, false],
  ])('%s', async (_, took, isCutOff) => {
    holdingTab({ isRunning: true });
    const shell = fakeShell();
    const { tools, asked } = toolsFor(
      shell,
      [refusal.atWork, refusal.desktopClosed, isCutOff ? 'opened' : refusal.atWork, 'opened'],
      () => 'stop',
    );
    const done = startMove(tools, subject);
    await pass();
    shell.send('installing');
    await pass(took);
    shell.send('running');
    await pass();
    expect(asked).toEqual([asks(false), asks(true), asks(isCutOff)]);
    if (!isCutOff) {
      // The strip offers the choice again: a dialog would close what the person has open by now.
      expect(shownStep()).toEqual({ kind: 'waiting', work: 'working' });
      moveNow(SUBJECT_KEY);
      await pass();
      expect(asked.at(-1)).toEqual(asks(true));
    }
    await done;
    expect(tools.ask).toHaveBeenCalledOnce();
    expect(tools.went).toHaveBeenCalledOnce();
  });

  it('goes at once also when that is pressed while the daemon is being asked', async () => {
    const { reply, give } = laterReply();
    const { tools, asked } = toolsFor(
      fakeShell('running'),
      [refusal.atWork, reply, 'opened'],
      () => 'wait',
    );
    const done = startMove(tools, subject);
    await pass(4000);
    expect(asked).toHaveLength(2);
    moveNow(SUBJECT_KEY);
    give(refusal.atWork);
    await done;
    expect(asked).toEqual([asks(false), asks(false), asks(true)]);
  });

  it('stays here when the person stops waiting for it', async () => {
    const tab = holdingTab({ isRunning: true });
    const { tools, asked } = toolsFor(
      fakeShell('running'),
      [refusal.atWork, 'opened'],
      () => 'wait',
    );
    const done = startMove(tools, subject);
    await pass(2000);
    dismissMove(SUBJECT_KEY);
    await done;
    patchChat(tab, { isRunning: false });
    await pass(10_000);
    expect(asked).toHaveLength(1);
    expect(shownStep()).toBeUndefined();
  });

  it('does not start an account again that the person stopped meanwhile', async () => {
    const tab = holdingTab({ isRunning: true });
    const shell = fakeShell('running');
    const { tools } = toolsFor(shell, [refusal.atWork, refusal.accountStopped], () => 'wait');
    const done = startMove(tools, subject);
    await pass(1500);
    useTerminalStore.getState().updateTab(tab, { phase: 'exited', endedByStop: true });
    await pass(1000);
    await done;
    expect(shell.bridge.open).not.toHaveBeenCalled();
    expect(shownStep()).toEqual({
      kind: 'failed',
      problem: { kind: 'refused', error: refusal.accountStopped },
    });
  });

  it('says so when it would not stop', async () => {
    const { tools } = toolsFor(fakeShell('running'), [refusal.atWork], () => 'stop');
    await startMove(tools, subject);
    expect(shownStep()).toEqual({
      kind: 'failed',
      problem: { kind: 'refused', error: refusal.atWork },
    });
  });
});

describe('a conversation Claude Desktop did not take', () => {
  it('says why on the strip, or to a person who sees none', async () => {
    const { tools } = toolsFor(fakeShell('running'), ['notSignedIn']);
    const problem = { kind: 'answer', answer: 'notSignedIn' };
    await startMove(tools, subject);
    expect(shownStep()).toEqual({ kind: 'failed', problem });
    expect(tools.report).toHaveBeenCalledExactlyOnceWith(problem);

    const gone = stripShown('work');
    await startMove(tools, subject);
    expect(tools.report).toHaveBeenCalledOnce();
    gone();
  });

  it('is handed over again when the person tries again', async () => {
    const { reply, give } = laterReply();
    const { tools } = toolsFor(fakeShell('running'), ['notSignedIn', reply]);
    await startMove(tools, subject);
    const done = startMove(tools, subject);
    // The words it answered to go at once.
    await pass();
    expect(shownStep()).toEqual({ kind: 'handing' });
    give('opened');
    await done;
    expect(shownStep()).toBeUndefined();
    expect(tools.went).toHaveBeenCalledOnce();
  });

  it('is forgotten once the person read why', async () => {
    const { tools } = toolsFor(fakeShell('running'), ['refused']);
    await startMove(tools, subject);
    dismissMove(SUBJECT_KEY);
    expect(shownStep()).toBeUndefined();
  });

  it('keeps the daemon’s own refusal', async () => {
    const crew = apiError('invalid_request', 'a crew runs it', { reason: 'crew' });
    const { tools } = toolsFor(fakeShell('running'), [crew]);
    await startMove(tools, subject);
    expect(shownStep()).toEqual({ kind: 'failed', problem: { kind: 'refused', error: crew } });
  });
});
