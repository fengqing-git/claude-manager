import { describe, expect, it } from 'vitest';
import type { ChatItem, NoticeCode } from '../chatModel';
import { groupRows, segmentRows, segmentStartBefore } from './rows';

const user = (id: string): ChatItem => ({ kind: 'user', id, text: id, images: [] });
const reply = (id: string): ChatItem => ({ kind: 'assistant', id, text: id });
const thought = (id: string): ChatItem => ({
  kind: 'thinking',
  id,
  text: 'thinking it over',
  startedAt: 0,
  endedAt: 0,
});
const notice = (id: string, code: NoticeCode, detail = ''): ChatItem => ({
  kind: 'notice',
  id,
  code,
  detail,
});
const resumed = (id: string, detail = 'daemon_restarted') => notice(id, 'host_ended', detail);
const summary = (id: string): ChatItem => ({
  kind: 'turn_summary',
  id,
  files: 0,
  durationMs: null,
  tokens: null,
  costUsd: null,
});

const ids = (items: readonly ChatItem[]) => groupRows(items).map((row) => row.id);

describe('marks where a conversation went on', () => {
  it('leaves only the last of marks with nothing said between them', () => {
    expect(
      ids([user('u1'), reply('a1'), resumed('m1', 'idle'), resumed('m2'), user('u2')]),
    ).toEqual(['u1', 'a1', 'm2', 'u2']);
  });

  it('counts the app’s own rows between them as nothing said', () => {
    expect(
      ids([
        user('u1'),
        reply('a1'),
        summary('s1'),
        resumed('m1'),
        notice('n1', 'replay_truncated'),
        resumed('m2', 'instance_stopping'),
        resumed('m3', 'exited'),
      ]),
    ).toEqual(['u1', 'a1', 's1', 'n1', 'm3']);
  });

  it('keeps every mark something was said or done after', () => {
    expect(
      ids([user('u1'), resumed('m1'), user('u2'), resumed('m2'), thought('t1'), resumed('m3')]),
    ).toEqual(['u1', 'm1', 'u2', 'm2', 't1', 'm3']);
  });

  it('stands between turns: the reply before it keeps its own line, under the reply', () => {
    const segments = segmentRows(
      groupRows([user('u1'), reply('a1'), resumed('m1'), user('u2'), reply('a2')]),
    );
    expect(segments.map((segment) => segment.kind)).toEqual([
      'prompt',
      'turn',
      'mark',
      'prompt',
      'turn',
    ]);
    const before = segments[1];
    expect(before?.kind === 'turn' && before.rows.map((row) => row.id)).toEqual(['a1']);
    expect(before?.kind === 'turn' && before.hasLine).toBe(true);
  });

  it('leaves no empty turn when the conversation stopped right after a prompt', () => {
    const segments = segmentRows(groupRows([user('u1'), resumed('m1'), user('u2')]));
    expect(segments.map((segment) => segment.kind)).toEqual(['prompt', 'mark', 'prompt']);
  });

  it('makes what follows it part of no reply, unless Claude speaks', () => {
    const quiet = segmentRows(groupRows([user('u1'), resumed('m1'), notice('n1', 'turn_stopped')]));
    expect(quiet.at(-1)).toMatchObject({ kind: 'turn', key: 'turn-m1', hasLine: false });
    const spoken = segmentRows(groupRows([user('u1'), resumed('m1'), reply('a2')]));
    expect(spoken.at(-1)).toMatchObject({ kind: 'turn', key: 'turn-m1', hasLine: true });
  });

  it('starts the first turn drawn after a mark above the window', () => {
    const rows = groupRows([user('u1'), reply('a1'), resumed('m1'), reply('a2')]);
    expect(segmentStartBefore(rows, 3)).toEqual({ after: 'm1', isAfterSummary: true });
  });
});
