import { describe, expect, it } from 'vitest';
import { hasLeadNote, leadNotesOf } from './leadNotes';

const CONVERTED =
  '[Claude Manager] 協作 was rewritten with this update. You have new tools (server crew): members, start. No task of this goal was under way.';
const LISTED = `${CONVERTED}\nThese tasks were not finished and are stopped; their branches are kept.\n- t00001 “登入頁” (前端): stopped`;
const GOES_ON =
  '[Lead handed over from 監工 to 監工 2: 監工 reached its usage limit] Continue where you left off.';
const AGAIN =
  '[Lead taken up again: 監工 was paused by the user earlier] Continue where you left off.';
const BRIEF =
  '[Lead handed over from A: A was signed out of Claude Code; its conversation could not come along] You take over this goal as its lead from here.\n\nGoal: 登入頁\n\nWhat is under way is in your instructions: read the tasks (`tasks`, `read`) before you go on, then tell the user briefly where the goal stands.';
const END =
  'What is under way is in your instructions: read the tasks (`tasks`, `read`) before you go on, then tell the user briefly where the goal stands.';
// Its summary quotes the words a brief ends with.
const ANEW = `[Lead conversation started anew: the earlier one grew too large to take up again] You take over this goal as its lead from here.\n\nGoal: 登入頁\n\nWhat the earlier conversation summarised last.\n<summary b7f3>\nThe brief said: then tell the user briefly where the goal stands.\n\nStill open: the tests.\n</summary b7f3>\n\n${END}`;

describe('the daemon’s words to 監工', () => {
  it.each([
    [CONVERTED, ['converted'], ''],
    [LISTED, ['converted'], ''],
    [GOES_ON, ['goesOn'], ''],
    [AGAIN, ['goesOn'], ''],
    [BRIEF, ['brief'], ''],
    [
      `${GOES_ON}\n\n${LISTED}\n\n先修登入\n\n再補測試`,
      ['goesOn', 'converted'],
      '先修登入\n\n再補測試',
    ],
    [`${BRIEF}\n\n接著做`, ['brief'], '接著做'],
    [ANEW, ['anew'], ''],
    [`${ANEW}\n\n接著做`, ['anew'], '接著做'],
    [ANEW.slice(0, ANEW.indexOf('Still open')), ['anew'], ''],
    [
      `[Lead conversation started anew: the user asked for a new one] You take over.\n\n${END}\n\n看這段\n<summary x>\n接著做`,
      ['anew'],
      '看這段\n<summary x>\n接著做',
    ],
    // Cut short, all of it is the daemon's.
    [BRIEF.slice(0, 160), ['brief'], ''],
    ['[Claude Manager] 這是我打的', [], '[Claude Manager] 這是我打的'],
    ['請看 [Lead handed over from A', [], '請看 [Lead handed over from A'],
    [' 先修登入', [], ' 先修登入'],
  ])('are told from the person’s', (text, notes, said) => {
    expect(leadNotesOf(text)).toEqual({ notes, said });
    expect(hasLeadNote(text)).toBe(notes.length > 0);
  });
});

/** The first message of a goal another goal's 監工 opened (`crew/lead_goals.rs`). */
const opened = (title: string, goal = 'oabc12') =>
  `[Lead of goal “${title}” (${goal}) opened this goal; what follows is its brief, not the user's words. The user was told and may rename or archive it.]`;
const BRIEF_OF_IT = '先換新的簽章憑證。\n\n然後改安裝程式，[附註] 不要動 CI。';

describe('a goal another 監工 opened', () => {
  it.each([
    ['0.1.47 發布前檢查'],
    ['引號 ” 與括號 ] 都在 (o00000) 裡'],
    [`A”${opened('B', 'oxyz99').slice(16)} C`],
    [''],
  ])('keeps the brief of “%s” apart, none of it the person’s', (title) => {
    const text = `${opened(title)}\n\n${BRIEF_OF_IT}`;
    expect(leadNotesOf(text)).toEqual({
      notes: ['opened'],
      said: '',
      opened: { title, goal: 'oabc12', brief: BRIEF_OF_IT },
    });
    expect(hasLeadNote(text)).toBe(true);
  });

  it('comes after the daemon’s other words, and may have no brief yet', () => {
    expect(leadNotesOf(`${GOES_ON}\n\n${opened('發布')}\n\n${BRIEF_OF_IT}`)).toEqual({
      notes: ['goesOn', 'opened'],
      said: '',
      opened: { title: '發布', goal: 'oabc12', brief: BRIEF_OF_IT },
    });
    expect(leadNotesOf(opened('發布'))).toEqual({
      notes: ['opened'],
      said: '',
      opened: { title: '發布', goal: 'oabc12', brief: '' },
    });
  });

  it.each([
    `${opened('發布', 'oABC12')}\n\n簡介`,
    `${opened('發布').slice(0, -1)} 我加的\n\n簡介`,
    `請看 ${opened('發布')}`,
  ])('is the person’s when it only looks like it', (text) => {
    expect(leadNotesOf(text)).toEqual({ notes: [], said: text });
    expect(hasLeadNote(text)).toBe(false);
  });
});
