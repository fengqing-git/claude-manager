import { describe, expect, it } from 'vitest';
import {
  boundChatRecord,
  type ChatRecord,
  EMPTY_CHAT_RECORD,
  MAX_CHAT_RECORD_BYTES,
  parseChatRecord,
  recordBytes,
} from './chatRecord';

const FULL: ChatRecord = {
  v: 1,
  seenSeq: 42,
  launch: {
    resume: '0192e4c1-8f00-7000-8000-000000000001',
    fork: true,
    claim: null,
    mode: 'plan',
    worktree: { name: 'fix-it', base: 'head', setsBase: false, isExisting: true },
    model: 'opus',
    effort: 'xhigh',
  },
  cli: '2.1.325',
  session: '0192e4c1-8f00-7000-8000-000000000002',
  pane: 'terminal',
  draft: '半句話',
  waiting: [
    { id: 'w1', text: 'first', images: [], state: 'waiting' },
    { id: 'w2', text: 'with a photo', images: ['img1'], state: 'failed', isMissingImages: true },
  ],
  cards: [
    { id: 'request-3', planMode: 'acceptEdits' },
    { id: 'request-4', summary: 'Always allow Bash(ls)' },
  ],
  rewind: { promptId: 'user-2', ref: '0192e4c1-8f00-7000-8000-000000000003', text: 'before this' },
  outbox: [
    { kind: 'report', report: { id: 's-1', title: 'Docs', outcome: 'answer', reply: 'Done.' } },
    { kind: 'message', text: 'A brief' },
  ],
};

const kib = (count: number, letter = 'x') => letter.repeat(count * 1024);

describe('the chat part of a record', () => {
  it('reads back as it was written', () => {
    expect(parseChatRecord(JSON.parse(JSON.stringify(FULL)))).toEqual(FULL);
  });

  it('keeps a launch that was never ready without a model or an effort', () => {
    const launch = { resume: null, fork: false, claim: 'c-1', mode: null, worktree: null };
    expect(parseChatRecord({ v: 1, launch }).launch).toEqual(launch);
    expect(parseChatRecord({ v: 1, launch: { ...launch, effort: null } }).launch).toEqual({
      ...launch,
      effort: null,
    });
  });

  it('reads anything missing or unreadable as not there, and leaves the rest', () => {
    expect(parseChatRecord(undefined)).toEqual(EMPTY_CHAT_RECORD);
    expect(parseChatRecord([FULL])).toEqual(EMPTY_CHAT_RECORD);
    expect(parseChatRecord({})).toEqual(EMPTY_CHAT_RECORD);
    const odd = parseChatRecord({
      ...FULL,
      seenSeq: -3,
      pane: 'sideways',
      draft: 7,
      unknown: { deep: true },
      waiting: [{ id: 'w1', text: 'kept', images: [] }, { id: '../x', text: 'no' }, 'junk'],
      cards: [{ id: 'request-1', planMode: 'yolo', summary: 'Allowed' }, { planMode: 'auto' }],
      rewind: { promptId: 'user-1' },
      outbox: [
        { kind: 'team', notification: {} },
        { kind: 'message', text: '' },
      ],
    });
    expect(odd).toMatchObject({
      seenSeq: 0,
      pane: null,
      draft: '',
      waiting: [{ id: 'w1', text: 'kept', images: [], state: 'waiting' }],
      cards: [{ id: 'request-1', summary: 'Allowed' }],
      rewind: null,
      outbox: [],
      launch: FULL.launch,
      session: FULL.session,
    });
  });

  it('reads a record of another version as empty', () => {
    expect(parseChatRecord({ ...FULL, v: 2 })).toEqual(EMPTY_CHAT_RECORD);
  });

  it('takes a waiting message whose pictures it cannot all read as missing some', () => {
    const [entry] = parseChatRecord({
      v: 1,
      waiting: [{ id: 'w1', text: 'photos', images: ['img1', '/etc/passwd', 'img2'] }],
    }).waiting;
    expect(entry).toEqual({
      id: 'w1',
      text: 'photos',
      images: ['img1', 'img2'],
      state: 'waiting',
      isMissingImages: true,
    });
  });
});

describe('bounding the chat part', () => {
  it('leaves a record that fits as it is', () => {
    expect(boundChatRecord(FULL)).toBe(FULL);
  });

  it('stays well under the host’s 256 KiB', () => {
    expect(MAX_CHAT_RECORD_BYTES).toBeLessThanOrEqual(192 * 1024);
  });

  it('lets answered cards go first, oldest first', () => {
    const cards = Array.from({ length: 100 }, (_, index) => ({
      id: `request-${index}`,
      summary: kib(1),
    }));
    const bounded = boundChatRecord({ ...FULL, cards }, 50 * 1024);
    expect(recordBytes(bounded)).toBeLessThanOrEqual(50 * 1024);
    expect(bounded.cards.length).toBeGreaterThan(0);
    expect(bounded.cards.at(-1)?.id).toBe('request-99');
    expect(bounded.draft).toBe(FULL.draft);
    expect(bounded.waiting).toEqual(FULL.waiting);
  });

  it('lets the draft go next, then what waited to go in, then the newest waiting messages', () => {
    const record: ChatRecord = {
      ...FULL,
      cards: [{ id: 'request-1', summary: kib(4) }],
      draft: kib(40, 'd'),
      outbox: [
        { kind: 'message', text: kib(20, 'a') },
        { kind: 'message', text: kib(20, 'b') },
      ],
      waiting: [
        { id: 'w1', text: kib(30, '1'), images: [], state: 'waiting' },
        { id: 'w2', text: kib(30, '2'), images: [], state: 'waiting' },
      ],
    };
    const noDraft = boundChatRecord(record, 110 * 1024);
    expect(noDraft).toMatchObject({ cards: [], draft: '' });
    expect(noDraft.outbox).toHaveLength(2);
    const fewerParcels = boundChatRecord(record, 90 * 1024);
    expect(fewerParcels.outbox).toEqual([record.outbox[1]]);
    expect(fewerParcels.waiting).toHaveLength(2);
    const oldestWaiting = boundChatRecord(record, 40 * 1024);
    expect(oldestWaiting).toMatchObject({ outbox: [], waiting: [{ id: 'w1' }] });
    for (const limit of [110, 90, 40]) {
      expect(recordBytes(boundChatRecord(record, limit * 1024))).toBeLessThanOrEqual(limit * 1024);
    }
  });

  it('counts what text takes once written, not its characters', () => {
    const wide = boundChatRecord({ ...FULL, draft: '字'.repeat(30 * 1024) }, 64 * 1024);
    expect(wide.draft).toBe('');
  });
});
