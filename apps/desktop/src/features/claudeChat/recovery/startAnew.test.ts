import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { QueuedMessage } from '@/gen/proto';
import { INITIAL_CHAT } from '../chatModel';
import { useChatStore } from '../chatStore';
import { EMPTY_DRAFT, readDraft, setDraftText, useDraftStore } from '../draft/draftStore';
import { walkUp } from '../promptHistory/promptWalk';
import { createDaemonChat } from '../viewer/daemonState';
import { putDaemonChat } from '../viewer/daemonStore';
import { chatRef, SESSION } from '../viewer/fixtures/daemonLog';
import { peekLaunchChoice } from '../worktree/worktreeLaunch';
import { startAnew } from './startAnew';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal: vi.fn(),
  readTerminalTail: () => '',
}));
vi.mock('../promptHistory/historyPages', () => ({
  loadPage: async () => ({ prompts: ['Sent long ago'] }),
}));

const terminal = () => useTerminalStore.getState();
const tabOf = (id: string | null) => terminal().tabs[id ?? ''];

const queued = (text: string, images: QueuedMessage['images'] = []): QueuedMessage => ({
  id: `id-${text}`,
  key: 'key',
  text,
  images,
  isFailed: false,
});

/** An ended tab on the conversation, with what this window knows to wait in it. */
function endedTab(queue: QueuedMessage[] | null) {
  const id = terminal().openTab(3, 'claude', '/work', {
    chat: true,
    resume: SESSION,
    mode: 'plan',
    engine: 'desktop',
  });
  terminal().updateTab(id, { phase: 'exited', exitCode: 1 });
  if (queue) {
    const chat = createDaemonChat(chatRef());
    putDaemonChat(id, { ...chat, viewer: { ...chat.viewer, queue } });
  }
  return id;
}

afterEach(() => {
  terminal().closeAll();
  useDraftStore.setState({ drafts: {} });
  useChatStore.setState({ chats: {}, viewers: {} });
});

describe('a new conversation in place of one without a record', () => {
  it('is in the same folder with the same settings, on screen, and resumes nothing', () => {
    const parent = terminal().openTab(3, 'claude', '/work', { chat: true });
    const ended = endedTab([]);
    terminal().setParent(ended, parent);
    const last = terminal().openTab(3, 'shell', '/elsewhere');
    useChatStore.setState({
      chats: {
        [ended]: {
          ...INITIAL_CHAT,
          pickedModel: 'opus',
          effort: 'high',
          worktree: { name: 'login', branch: 'worktree-login', isManaged: true, path: '/w/login' },
        } as never,
      },
    });
    const id = startAnew(ended);
    expect(tabOf(id)).toMatchObject({
      kind: 'claude',
      chat: true,
      cwd: '/work',
      parent,
      mode: 'plan',
      worktree: { name: 'login', isExisting: true },
    });
    expect(tabOf(id)?.resume).toBeUndefined();
    expect(peekLaunchChoice(id ?? '')).toEqual({ model: 'opus', effort: 'high' });
    expect(terminal().active[3]).toBe(id);
    expect(terminal().order[3]).toEqual([parent, id, last]);
  });

  it('works with the sign-in the old one chose', () => {
    expect(tabOf(startAnew(endedTab([])))?.engine).toBe('desktop');
  });

  it('has what was in the box and what still waited in its own, none of it sent', () => {
    const ended = endedTab([queued('first'), queued('then this')]);
    setDraftText(ended, 'half a thought');
    const id = startAnew(ended) ?? '';
    expect(readDraft(id).text).toBe('first\n\nthen this\n\nhalf a thought');
    expect(tabOf(ended)).toBeUndefined();
  });

  it('has what was being written, not the old message ↑ brought up over it', async () => {
    const ended = endedTab(null);
    setDraftText(ended, 'half a thought');
    walkUp(ended, (text) => setDraftText(ended, text));
    await vi.waitFor(() => expect(readDraft(ended).text).toBe('Sent long ago'));
    expect(readDraft(startAnew(ended) ?? '').text).toBe('half a thought');
    expect(readDraft(ended)).toBe(EMPTY_DRAFT);
  });

  it.each([
    ['holds a picture', [queued('look', [{ id: 'shot', mediaType: 'image/png' } as never])]],
    ['is not known after a relaunch', null],
  ])('leaves the old tab with what waits there when that %s', (_why, queue) => {
    const ended = endedTab(queue);
    setDraftText(ended, 'half a thought');
    const id = startAnew(ended) ?? '';
    expect(readDraft(id).text).toBe('half a thought');
    expect(readDraft(ended)).toBe(EMPTY_DRAFT);
    expect(tabOf(ended)).toMatchObject({ resume: SESSION, phase: 'exited' });
    expect(terminal().order[3]).toEqual([ended, id]);
  });
});
