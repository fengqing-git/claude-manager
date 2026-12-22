import type {
  ChatRef,
  DeskNotice,
  DeskNoticeBody,
  DeskNoticeQuestion,
  DeskNoticeSource,
} from '@/ipc/types';

// Made-up notices, for tests.

export const chat: ChatRef = {
  instance: '0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10',
  session: 's-1',
};

const source: DeskNoticeSource = {
  account: { id: chat.instance, name: 'Work', color: 'blue' },
  chat: 'Fix login',
};

/** A notice of `body`, answered in its conversation unless `more` says otherwise. */
export function noticeOf(
  id: string,
  body: DeskNoticeBody,
  more: Partial<DeskNotice> = {},
): DeskNotice {
  return {
    id,
    group: 'needsYou',
    at: new Date(Date.now() - 60_000).toISOString(),
    source,
    brief: { who: 'Work', what: `brief of ${id}` },
    body,
    answer: { kind: 'chatCard', chat, card: `card-${id}` },
    canAllow: false,
    opens: { kind: 'chat', chat },
    ...more,
  };
}

export const single: DeskNoticeQuestion = {
  text: 'Which database?',
  options: [{ label: 'Postgres', isRecommended: true }, { label: 'SQLite' }],
  isMulti: false,
};

export const multi: DeskNoticeQuestion = {
  text: 'Which formats?',
  options: [{ label: 'CSV' }, { label: 'PDF' }],
  isMulti: true,
};

export const question = (id: string, ...questions: DeskNoticeQuestion[]) =>
  noticeOf(id, { kind: 'question', questions });

export const approval = (id: string, more: Partial<DeskNotice> = {}) =>
  noticeOf(id, { kind: 'approval', tool: 'Bash', text: 'cargo test' }, { canAllow: true, ...more });

export const finished = (id: string, more: Partial<DeskNotice> = {}) =>
  noticeOf(
    id,
    { kind: 'chatFinished', text: 'All tests pass.' },
    { group: 'finished', staysSecs: 8, answer: { kind: 'chat', chat }, ...more },
  );
