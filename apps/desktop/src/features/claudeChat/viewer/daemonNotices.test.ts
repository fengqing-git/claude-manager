import { describe, expect, it } from 'vitest';
import type { ChatItem } from '@/gen/proto';
import { applyViewerInput, type ViewerInput } from './chatViewer';
import { projectDaemonChat } from './daemonProjection';
import { addLocalNotice, createDaemonChat, type DaemonChatState } from './daemonState';
import { DaemonLog, iso, START_MS } from './fixtures/daemonLog';
import { WORDS } from './fixtures/desktopFrame';
import { assistantBody, userBody } from './fixtures/messages';

const PAGE = 'record-newest';

function feed(state: DaemonChatState, input: ViewerInput): DaemonChatState {
  return { ...state, viewer: applyViewerInput(state.viewer, input).viewer };
}

/** An item of the record, as `chat.items` pages it: orders of the session file's own. */
const recorded = (id: string, at: number, body: ChatItem['body']): ChatItem => ({
  id,
  order: 480_000_000 + at * 1024,
  at: iso(START_MS - 86_400_000 + at * 60_000),
  body,
});

const PAST: ChatItem[] = [
  recorded('past-u', 1, userBody('登入後過一陣子就被登出')),
  recorded('past-a', 2, assistantBody('找到了：token 到期前沒有更新。')),
];

/** A tab taken up again: the notice comes first, then the watch, the record's past, and what is said next. */
function resumedTab(notify: (state: DaemonChatState) => DaemonChatState) {
  const log = new DaemonLog();
  let state = notify(createDaemonChat(log.chat));
  state = feed(state, { kind: 'opened', opened: log.opened(undefined, PAGE) });
  expect(state.viewer.loadingEarlier).toBe(PAGE);
  state = feed(state, { kind: 'earlier', cursor: PAGE, page: { items: PAST } });
  log.add('user-9', userBody('好，直接修'));
  log.add('assistant-10', assistantBody('改好了。'));
  state = feed(state, { kind: 'events', batch: log.batch() });
  return projectDaemonChat(state, WORDS).items;
}

describe('notices of a tab on the daemon’s engine', () => {
  it('keep where the conversation went on between its past and what is said after', () => {
    const items = resumedTab((state) =>
      addLocalNotice(state, 'host_ended', 'daemon_restarted', START_MS),
    );
    expect(items.map((item) => (item.kind === 'notice' ? item.code : item.id))).toEqual([
      'past-u',
      'past-a',
      'host_ended',
      'user-9',
      'assistant-10',
    ]);
    expect(items[2]).toMatchObject({ detail: 'daemon_restarted', at: START_MS });
  });

  it('put a mark said with the conversation under way after what was held then', () => {
    const log = new DaemonLog();
    log.add('user-5', userBody('第一句'));
    let state = createDaemonChat(log.chat);
    state = feed(state, { kind: 'opened', opened: log.opened() });
    state = addLocalNotice(state, 'host_ended', 'idle');
    log.add('user-6', userBody('第二句'));
    state = feed(state, { kind: 'events', batch: log.batch() });
    const items = projectDaemonChat(state, WORDS).items;
    expect(items.map((item) => (item.kind === 'notice' ? item.code : item.id))).toEqual([
      'user-5',
      'host_ended',
      'user-6',
    ]);
  });

  it('leave every other notice after everything, as before', () => {
    const items = resumedTab((state) => addLocalNotice(state, 'submit_failed', ''));
    expect(items.at(-1)).toMatchObject({ kind: 'notice', code: 'submit_failed' });
    expect(items.at(-1)).not.toHaveProperty('at');
  });
});
