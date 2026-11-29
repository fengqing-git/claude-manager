import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { apiError } from '@/ipc/errors';
import { sampleChecks } from '@/ipc/mock/teams/checks';
import type { TeamCheckDef, TeamMatrixCell } from '@/ipc/types';
import {
  cellsToSave,
  draftSpot,
  finalIdsOf,
  matrixRefusalOf,
  sameCells,
  startDraft,
  toggleSpot,
} from './matrixDraft';
import { matrixRefusalWords } from './matrixWords';

const t = i18n.t;
const checks = sampleChecks();
const check = (id: string) => checks.find((one) => one.id === id) as TeamCheckDef;
const cells = (...list: [TeamMatrixCell['platform'], string][]): TeamMatrixCell[] =>
  list.map(([platform, id]) => ({ platform, check: id }));
/** The sample project's own final checks: e2e and mac-build. */
const finals = finalIdsOf(checks);

describe('editing a goal’s acceptance matrix', () => {
  it('ticks a check where it may run, and only there when it names its platform', () => {
    const draft = cells(['linux', 'lint']);
    expect(draftSpot(draft, check('lint'), 'linux', finals)).toBe('on');
    expect(draftSpot(draft, check('lint'), 'mac', finals)).toBe('off');
    expect(draftSpot(draft, check('mac-build'), 'linux', finals)).toBe('elsewhere');
    expect(draftSpot(draft, check('unit'), 'mac', finals)).toBe('off');
  });

  it('keeps the project’s own final checks running where they say, whatever else is ticked', () => {
    // e2e runs on Linux by itself: that spot is not the person's to tick.
    expect(draftSpot([], check('e2e'), 'linux', finals)).toBe('always');
    // A final check of no platform put on Mac too: only the Mac cell is added, and its Linux
    // run goes on by itself.
    const finalAnywhere: TeamCheckDef = { ...check('unit'), id: 'smoke', when: ['final'] };
    const own = finalIdsOf([...checks, finalAnywhere]);
    const onMac = toggleSpot([], finalAnywhere, 'mac', own);
    expect(onMac).toEqual(cells(['mac', 'smoke']));
    expect(draftSpot(onMac, finalAnywhere, 'linux', own)).toBe('always');
    // A cell on its own platform (as 監工 may set) can be taken off: it runs there anyway.
    const named = cells(['linux', 'smoke'], ['mac', 'smoke']);
    expect(draftSpot(named, finalAnywhere, 'linux', own)).toBe('on');
    const off = toggleSpot(named, finalAnywhere, 'linux', own);
    expect(off).toEqual(cells(['mac', 'smoke']));
    expect(draftSpot(off, finalAnywhere, 'linux', own)).toBe('always');
  });

  it('takes a project without final checks to run its task checks at the end, as phase 2 does', () => {
    // A list from the old single command: only `default`, run after each task.
    const migrated = checks.filter((one) => one.id === 'default');
    const own = finalIdsOf(migrated);
    expect([...own]).toEqual(['default']);
    expect(draftSpot([], check('default'), 'linux', own)).toBe('always');
    // Put on Mac, it keeps its Linux run without a cell.
    const onMac = toggleSpot([], check('default'), 'mac', own);
    expect(onMac).toEqual(cells(['mac', 'default']));
    expect(draftSpot(onMac, check('default'), 'linux', own)).toBe('always');
    // A project with a final check of its own: its task checks are only that.
    expect(finals.has('default')).toBe(false);
    expect(draftSpot([], check('default'), 'linux', finals)).toBe('off');
  });

  it('has room for 16 cells, and no more', () => {
    const many: TeamCheckDef[] = Array.from({ length: 9 }, (_, index) => ({
      id: `c${index}`,
      command: 'true',
      timeoutMinutes: 1,
      when: ['task'],
    }));
    // The project's final check is another one: these run only where they are ticked.
    let draft: TeamMatrixCell[] = [];
    for (const one of many) {
      draft = toggleSpot(toggleSpot(draft, one, 'linux', finals), one, 'mac', finals);
    }
    expect(draft).toHaveLength(16);
    expect(draftSpot(draft, many[8] as TeamCheckDef, 'linux', finals)).toBe('full');
    expect(toggleSpot(draft, many[8] as TeamCheckDef, 'linux', finals)).toEqual(draft);
    // Room again once one is unticked.
    const freed = toggleSpot(draft, many[0] as TeamCheckDef, 'linux', finals);
    expect(draftSpot(freed, many[8] as TeamCheckDef, 'linux', finals)).toBe('off');
  });

  it('starts from the cells the project still lists, saying which it lets go of', () => {
    const before = cells(['linux', 'lint'], ['mac', 'e2e-win'], ['windows', 'e2e-win']);
    expect(startDraft(before, checks)).toEqual({
      draft: cells(['linux', 'lint']),
      dropped: ['e2e-win'],
    });
  });

  it('keeps the order cells ran in and puts new ones in the list’s order', () => {
    const before = cells(['mac', 'unit'], ['linux', 'lint']);
    const draft = [...cells(['linux', 'unit']), ...before, ...cells(['mac', 'lint'])];
    expect(cellsToSave(before, draft, checks)).toEqual(
      cells(['mac', 'unit'], ['linux', 'lint'], ['mac', 'lint'], ['linux', 'unit']),
    );
    expect(sameCells(before, cellsToSave(before, before, checks))).toBe(true);
    expect(sameCells(before, [...before].reverse())).toBe(false);
  });

  it('reads the daemon’s refusal back to the cell at fault, in plain words', () => {
    const sent = cells(['linux', 'lint'], ['linux', 'mac-build']);
    const refused = apiError('invalid_request', 'cell 2: the check runs on mac only', {
      field: 'cells',
      reason: 'platform_mismatch',
      index: '1',
    });
    const refusal = matrixRefusalOf(refused, sent);
    expect(refusal).toEqual({ reason: 'platform_mismatch', cell: sent[1] });
    expect(refusal && matrixRefusalWords(refusal, checks, t)).toBe(
      '「Mac 版建置」只在 Mac 跑，不能放在 Linux。',
    );
    const words = (reason: string, index?: string) => {
      const found = matrixRefusalOf(
        apiError('invalid_request', 'refused', {
          field: 'cells',
          reason,
          ...(index === undefined ? {} : { index }),
        }),
        sent,
      );
      return found ? matrixRefusalWords(found, checks, t) : null;
    };
    expect(words('too_many')).toBe('一個目標最多 16 格，先取消幾格。');
    expect(words('unknown_check', '0')).toBe('專案清單裡沒有「Lint 與型別檢查」這個驗收。');
    expect(words('repeated', '0')).toBe('Linux 的「Lint 與型別檢查」勾了兩次。');
    expect(words('platform_unavailable', '1')).toBe('這台電腦跑不了 Linux 的驗收。');
    expect(words('no_member_for_platform', '1')).toBe('團隊裡沒有成員能在 Linux 建置和測試。');
    expect(words('bad_id', '0')).toBe('「Lint 與型別檢查」不是驗收清單的格式。');
    expect(words('something_new', '0')).toBe('沒有存下來，請再試一次。');
    expect(
      matrixRefusalOf(apiError('invalid_request', 'not a goal id', { field: 'goal' }), sent),
    ).toBeNull();
    expect(matrixRefusalOf(apiError('not_found', 'goal gone'), sent)).toBeNull();
  });
});
