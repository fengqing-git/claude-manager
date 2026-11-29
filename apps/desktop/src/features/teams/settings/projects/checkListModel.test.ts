import { describe, expect, it } from 'vitest';
import type { TeamCheckDef } from '@/ipc/types';
import {
  checkEditorKind,
  checkIssues,
  checkOf,
  draftOf,
  keyTarget,
  landingAt,
  listIssues,
  moved,
  refusalOf,
  sameChecks,
  suggestId,
  withCheck,
  withCheckBack,
  withSettings,
} from './checkListModel';

const check = (id: string, change: Partial<TeamCheckDef> = {}): TeamCheckDef => ({
  id,
  command: `run ${id}`,
  timeoutMinutes: 10,
  when: ['task'],
  ...change,
});

describe('which check editor the team file shows', () => {
  const project = { team: 't', folder: '/f', checkTimeoutMinutes: 10 };
  it('shows the list when the daemon answers integrations or a project has a list', () => {
    expect(checkEditorKind([], false, [project])).toBe('list');
    expect(checkEditorKind(undefined, false, [{ ...project, checks: [check('a')] }])).toBe('list');
    expect(checkEditorKind(null, false, [{ ...project, checks: [check('a')] }])).toBe('list');
  });

  it('keeps the single command for an older daemon, and waits while it is unknown', () => {
    expect(checkEditorKind(null, false, [project])).toBe('single');
    expect(checkEditorKind(undefined, true, [])).toBe('single');
    expect(checkEditorKind(undefined, false, [project])).toBe('unknown');
    expect(checkEditorKind(undefined, false, undefined)).toBe('unknown');
  });
});

describe('a check’s problems, as the daemon would refuse them', () => {
  it('finds none in a good check', () => {
    expect(checkIssues(check('lint-2_a', { name: 'n'.repeat(80) }), ['other'])).toEqual([]);
    expect(checkIssues(check('a', { command: 'set -e\npnpm test' }), [])).toEqual([]);
  });

  it('names each field’s problem', () => {
    expect(checkIssues(check(''), [])).toEqual(['idEmpty']);
    expect(checkIssues(check('Lint'), [])).toEqual(['idChars']);
    expect(checkIssues(check('a b'), [])).toEqual(['idChars']);
    expect(checkIssues(check('x'.repeat(33)), [])).toEqual(['idLong']);
    expect(checkIssues(check('lint'), ['lint'])).toEqual(['idRepeated']);
    expect(checkIssues(check('a', { name: 'two\nlines' }), [])).toEqual(['nameLines']);
    expect(checkIssues(check('a', { name: '字'.repeat(81) }), [])).toEqual(['nameLong']);
    expect(checkIssues(check('a', { command: '  ' }), [])).toEqual(['commandEmpty']);
    expect(checkIssues(check('a', { command: 'a\0b' }), [])).toEqual(['commandNul']);
    // Bytes, not characters: 1,366 three-byte characters are past 4,096 bytes.
    expect(checkIssues(check('a', { command: '測'.repeat(1366) }), [])).toEqual(['commandLong']);
    expect(checkIssues(check('a', { command: '測'.repeat(1365) }), [])).toEqual([]);
    expect(checkIssues(check('a', { timeoutMinutes: 0 }), [])).toEqual(['timeoutRange']);
    expect(checkIssues(check('a', { timeoutMinutes: 121 }), [])).toEqual(['timeoutRange']);
    expect(checkIssues(check('a', { timeoutMinutes: 2.5 }), [])).toEqual(['timeoutRange']);
    expect(checkIssues(check('a', { when: [] }), [])).toEqual(['whenNone']);
    expect(checkIssues(check('a', { when: ['task', 'task'] }), [])).toEqual(['whenRepeated']);
  });

  it('marks a repeated id on the later row, and a list past 16', () => {
    const result = listIssues([check('a'), check('b'), check('a')]);
    expect(result.rows).toEqual([[], [], ['idRepeated']]);
    expect(result.isFull).toBe(false);
    expect(listIssues(Array.from({ length: 17 }, (_, at) => check(`c${at}`))).isFull).toBe(true);
  });

  it('sends a draft trimmed, the name and platform only when given, when in order', () => {
    const draft = {
      ...draftOf(),
      id: ' lint ',
      name: '  ',
      command: ' pnpm lint \n',
      when: ['final' as const, 'task' as const],
    };
    expect(checkOf(draft)).toEqual({
      id: 'lint',
      command: 'pnpm lint',
      timeoutMinutes: 10,
      when: ['task', 'final'],
    });
    expect(checkOf({ ...draft, name: ' Lint ', place: 'mac' })).toMatchObject({
      name: 'Lint',
      platform: 'mac',
    });
    expect(checkOf(draftOf(check('e2e', { platform: 'linux', name: 'E2E' })))).toEqual(
      check('e2e', { platform: 'linux', name: 'E2E' }),
    );
  });
});

describe('a refused list', () => {
  it('finds the row and its reason', () => {
    expect(
      refusalOf({
        code: 'invalid_request',
        message: '',
        params: { field: 'checks', index: '2', reason: 'bad_id' },
      }),
    ).toEqual({ kind: 'row', index: 2, reason: 'bad_id' });
    for (const reason of ['repeated', 'too_long', 'bad_name', 'out_of_range', 'no_when']) {
      expect(
        refusalOf({
          code: 'invalid_request',
          message: '',
          params: { field: 'checks', index: '0', reason },
        }),
      ).toEqual({ kind: 'row', index: 0, reason });
    }
  });

  it('falls back to a plain row message for a reason it does not know', () => {
    expect(
      refusalOf({
        code: 'invalid_request',
        message: '',
        params: { field: 'checks', index: '1', reason: 'new_reason' },
      }),
    ).toEqual({ kind: 'row', index: 1, reason: 'unknown' });
  });

  it('tells a full list, both fields and other refusals apart', () => {
    const params = (more: Record<string, string>) => ({
      code: 'invalid_request' as const,
      message: '',
      params: more,
    });
    expect(refusalOf(params({ field: 'checks', reason: 'too_long' }))).toEqual({ kind: 'full' });
    expect(refusalOf(params({ reason: 'both' }))).toEqual({ kind: 'list' });
    expect(refusalOf(params({ field: 'checks', index: 'x', reason: 'bad_id' }))).toEqual({
      kind: 'list',
    });
    expect(refusalOf(params({ field: 'folder' }))).toBeNull();
    expect(refusalOf({ code: 'disconnected', message: '' })).toBeNull();
  });
});

describe('moving a row', () => {
  it('takes it out and puts it where it lands', () => {
    expect(moved(['a', 'b', 'c', 'd'], 0, 2)).toEqual(['b', 'c', 'a', 'd']);
    expect(moved(['a', 'b', 'c', 'd'], 3, 0)).toEqual(['d', 'a', 'b', 'c']);
    expect(moved(['a', 'b'], 1, 1)).toEqual(['a', 'b']);
    expect(moved(['a', 'b'], 0, 9)).toEqual(['b', 'a']);
  });

  it('moves by keys within the list’s ends', () => {
    expect(keyTarget('ArrowUp', 0, 3)).toBe(0);
    expect(keyTarget('ArrowUp', 2, 3)).toBe(1);
    expect(keyTarget('ArrowDown', 2, 3)).toBe(2);
    expect(keyTarget('Home', 2, 3)).toBe(0);
    expect(keyTarget('End', 0, 3)).toBe(2);
    expect(keyTarget('a', 0, 3)).toBeNull();
  });

  it('lands by the rows’ middles, the dragged one left out', () => {
    const rects = [
      { top: 0, bottom: 40 },
      { top: 50, bottom: 90 },
      { top: 100, bottom: 140 },
    ];
    expect(landingAt(rects, 0, 10)).toBe(0);
    expect(landingAt(rects, 0, 80)).toBe(1);
    expect(landingAt(rects, 0, 130)).toBe(2);
    expect(landingAt(rects, 2, 5)).toBe(0);
    expect(landingAt(rects, 2, 60)).toBe(1);
  });
});

describe('an id from a name', () => {
  it('keeps letters and digits, lowercased', () => {
    expect(suggestId('Lint 與型別檢查', [])).toBe('lint');
    expect(suggestId('Mac 版建置', [])).toBe('mac');
    expect(suggestId('  Unit tests (fast) ', [])).toBe('unit-tests-fast');
    expect(suggestId('Ｅ２Ｅ', [])).toBe('e2e');
    expect(suggestId('Café build', [])).toBe('cafe-build');
    expect(suggestId('a'.repeat(40), [])).toBe('a'.repeat(32));
  });

  it('says check for a name with no letters it can keep, and numbers a taken one', () => {
    expect(suggestId('端對端測試', [])).toBe('check');
    expect(suggestId('', ['check'])).toBe('check-2');
    expect(suggestId('lint', ['lint', 'lint-2'])).toBe('lint-3');
    const long = 'b'.repeat(32);
    expect(suggestId(long, [long])).toBe(`${'b'.repeat(30)}-2`);
  });
});

describe('keeping and putting back a check', () => {
  it('changes when, where and how long, leaving the platform out for where the task runs', () => {
    const e2e = check('e2e', { platform: 'linux', name: 'E2E' });
    expect(withSettings(e2e, { place: 'work' })).toEqual(check('e2e', { name: 'E2E' }));
    expect(withSettings(e2e, { place: 'mac', timeoutMinutes: 60 })).toEqual(
      check('e2e', { name: 'E2E', platform: 'mac', timeoutMinutes: 60 }),
    );
    expect(withSettings(e2e, { when: ['final', 'task'] }).when).toEqual(['task', 'final']);
  });

  it('keeps a draft in place of the check it edits, else at the end', () => {
    const list = [check('a'), check('b')];
    expect(withCheck(list, 'b', check('c'))).toEqual({ list: [check('a'), check('c')], index: 1 });
    expect(withCheck(list, null, check('c'))).toEqual({
      list: [check('a'), check('b'), check('c')],
      index: 2,
    });
    expect(withCheck(list, 'gone', check('c')).index).toBe(2);
  });

  it('puts the list back when nothing changed since, else only the check', () => {
    const before = [check('a'), check('b'), check('c')];
    const after = [check('a'), check('c')];
    expect(withCheckBack(after, after, before, check('b'), 1)).toEqual(before);
    const changed = [check('c', { timeoutMinutes: 30 }), check('a')];
    expect(withCheckBack(changed, after, before, check('b'), 1)).toEqual([
      check('c', { timeoutMinutes: 30 }),
      check('b'),
      check('a'),
    ]);
    expect(withCheckBack([check('b')], after, before, check('b'), 1)).toBeNull();
  });

  it('compares lists whatever order the fields came in', () => {
    expect(
      sameChecks(
        [{ when: ['merge', 'task'], timeoutMinutes: 5, command: 'x', id: 'a' }],
        [check('a', { command: 'x', timeoutMinutes: 5, when: ['task', 'merge'] })],
      ),
    ).toBe(true);
    expect(sameChecks([check('a')], [check('a', { name: 'A' })])).toBe(false);
  });
});
