// Going back in a conversation with Antigravity, or going on in a copy of it, as it reaches the
// daemon, which has the copy made and may say why there is none.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { i18n } from '@/i18n';
import { DaemonError } from '@/ipc/errors';
import { toastQueue } from '@/ui/Toast';
import { type BranchResult, branch } from '../branch/branchActions';
import { takeHandover } from '../branch/handover';
import { tellNotBranched } from '../branch/notBranched';
import { type AgentTab, closeAgentTabs, openAgentTab } from './agentTabKit';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
  disposeTerminal: vi.fn(),
}));

const COPY = 'cccccccc-2222-4333-8444-555555555555';
const REF = 'step-7';
const PHOTO = { mediaType: 'image/png' as const, bytes: 3 };
const said = (text: string, ref: string, ...images: string[]) => ({
  kind: 'user' as const,
  text,
  images: images.map((id) => ({ ...PHOTO, id })),
  fromQueue: false,
  ref,
});

let tab: AgentTab;

const toasts = () => toastQueue.visibleToasts.map(({ content }) => content.title);
const opened = () => useTerminalStore.getState().active[4] as string;
const goBack = (kind: 'rewind' | 'fork') =>
  branch(tab.id, { at: REF, mode: 'before' }, kind, 'prompt', null);

beforeEach(async () => {
  toastQueue.clear();
  tab = await openAgentTab('antigravity', {}, (log) => {
    log.add('user-1', said('first', 'beginning'));
    log.add('user-2', said('like this', REF, 'one', 'two'));
  });
  tab.fake
    .answer('chat.ask', () => ({
      replies: [{ type: 'session_copied', id: COPY, prompt: 'like this', images: 2 }],
    }))
    .answer('chat.image', () => ({ mediaType: 'image/png', data: btoa('png') }));
});

afterEach(closeAgentTabs);

describe('going back to a message with pictures', () => {
  it('takes them along from the conversation that is left, which its bridge does not hand out', async () => {
    expect(await goBack('rewind')).toBe('done');
    expect(useTerminalStore.getState().tabs[tab.id]).toBeUndefined();
    expect(useTerminalStore.getState().tabs[opened()]).toMatchObject({
      provider: 'antigravity',
      resume: COPY,
    });
    const handover = takeHandover(opened());
    expect(handover).toMatchObject({ text: 'like this', saved: null });
    const pictures = await Promise.all((handover?.waiting ?? []).map((picture) => picture.text()));
    expect(pictures).toEqual(['png', 'png']);
    expect(toasts()).not.toContain(i18n.t('chat.queue.imagesLost', { count: 2 }));
  });

  it('says how many of them could not be had', async () => {
    tab.fake.answer('chat.image', (params) => {
      if ((params as { image: string }).image === 'one') throw new Error('gone');
      return { mediaType: 'image/png', data: btoa('png') };
    });
    expect(await goBack('fork')).toBe('done');
    expect(takeHandover(opened())?.waiting).toHaveLength(1);
    expect(toasts()).toEqual(['有 1 張相片沒能取回，請重新加入。']);
  });
});

describe('a copy that is not made', () => {
  const refused = (code: 'conversation_in_use' | 'conflict' | 'busy', params = {}) => {
    tab.fake.answer('chat.ask', () => {
      throw new DaemonError({ code, message: 'no', params });
    });
  };
  const IN_TERMINAL = 'errorReason.goesOnInTerminal';
  const CHANGED = 'errorReason.conversationChanged';

  it.each([
    ['conversation_in_use', { place: 'terminal' }, 'in_terminal', `${IN_TERMINAL}.title`],
    ['conflict', { reason: 'conversationChanged' }, 'changed', `${CHANGED}.title`],
    ['conflict', {}, 'failed', 'chat.branch.failed'],
    ['busy', {}, 'failed', 'chat.branch.failed'],
  ] as const)('says why: %s %o', async (code, params, result, title) => {
    refused(code, params);
    const order = [...(useTerminalStore.getState().order[4] ?? [])];
    for (const kind of ['rewind', 'fork'] as const) {
      const outcome: BranchResult = await goBack(kind);
      expect(outcome).toBe(result);
      tellNotBranched(outcome, i18n.t);
      expect(toasts()).toEqual([i18n.t(title)]);
      toastQueue.clear();
    }
    expect(useTerminalStore.getState().order[4]).toEqual(order);
  });
});
