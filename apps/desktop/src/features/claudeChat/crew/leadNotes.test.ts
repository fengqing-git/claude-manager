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
