// The lines the daemon and the plugin write of a switch are read here by the fixture all three are
// held to.
// The app's types leave Node out (`tsconfig.json`): what this needs of it comes in untyped.
// @ts-expect-error
import { readFileSync } from 'node:fs';
// @ts-expect-error
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import type { ToolItem } from '../chatModel';
import {
  cameOf,
  hasSwitchedInPart,
  hasSwitchedNone,
  isSwitchRefused,
  readSwitchLine,
  SWITCH_TOOL,
  type SwitchedSession,
  switchAsk,
  switchedSessions,
  switchRefusal,
} from './switchCall';

// Vitest runs in the app's folder.
// @ts-expect-error
const CRATES = resolve(process.cwd(), '../../crates');
const FIXTURE = resolve(CRATES, 'cm-daemon/tests/fixtures/sub_session_switch.json');
const CASES = JSON.parse(readFileSync(FIXTURE, 'utf8')) as (SwitchedSession & { line: string })[];
const LINES = CASES.map(({ line }) => line);

const answer = (lines: readonly string[]) =>
  `${lines.join('\n')}\n\nThe ones that wait switch once their turn ends.\n- not: "a" row`;

const call = (output: string, state: ToolItem['state'] = 'done'): ToolItem => ({
  kind: 'tool',
  id: 'switch',
  tool: SWITCH_TOOL,
  input: { model: 'opus' },
  state,
  output,
});

describe('the lines of a switch', () => {
  it.each(CASES)('reads $line', ({ line, ...row }) => {
    expect(readSwitchLine(line)).toEqual(row);
  });

  it('reads all of an answer, and none of the words for Claude under it', () => {
    expect(switchedSessions(call(answer(LINES)))).toEqual(CASES.map(({ line, ...row }) => row));
    expect(switchedSessions(call(LINES.join('\r\n')))).toHaveLength(LINES.length);
  });

  it('counts each as the daemon does', () => {
    expect(CASES.map((row) => [row.title, cameOf(row)])).toEqual([
      ['Docs', 'switched'],
      ['The "old" list — part 2', 'switched'],
      ['CI', 'waiting'],
      ['Logs', 'waiting'],
      ['Fast', 'failed'],
      ['Small', 'modelOnly'],
      ['Other sign-in', 'failed'],
      ['Refused', 'failed'],
      ['Mute', 'failed'],
      ['Slow', 'failed'],
      ['Mine', 'failed'],
      ['Gone', 'closed'],
      ['', 'closed'],
    ]);
    const so = { name: 'x', came: 'already' } as const;
    expect(cameOf({ id: 'a', title: '', model: so, effort: so })).toBe('already');
    const waits = { name: 'x', came: 'waiting' } as const;
    expect(cameOf({ id: 'a', title: '', model: so, effort: waits })).toBe('waiting');
  });

  it('takes a title whole, whatever marks are in it', () => {
    const titled = (title: string) => readSwitchLine(`- a: "${title}" — effort low: switched`);
    for (const title of ['" — ', 'A" — "B', 'model Opus 5.6: switched', '- b: "C" — not opened']) {
      expect(titled(title)?.title).toBe(title);
    }
  });

  it('reads what it was at while it waits, in whatever words', () => {
    const at = (status: string) =>
      readSwitchLine(`- a: "A" — ${status}; effort low: waits`)?.status;
    expect(at('waiting for the person')).toBe('waiting for the person');
    expect(at('finished, not seen yet')).toBe('finished, not seen yet');
  });

  it.each([
    ['another form', 'Switched 2 of 3.'],
    ['nothing', ''],
    ['one line among them that does not read', `${LINES[0]}\n- b: "B" — model Opus 5.6: maybe`],
    ['a line cut short', `${LINES[0]}\n${LINES[1]?.slice(0, 40)}`],
    ['a sub-session with nothing of it told', '- a: "A" — working'],
  ])('reads nothing of %s', (_, output) => {
    expect(switchedSessions(call(output))).toBeNull();
  });

  it('are none before the answer is there, nor in an error', () => {
    expect(switchedSessions(call(answer(LINES), 'running'))).toBeNull();
    expect(switchedSessions(call(answer(LINES), 'error'))).toBeNull();
  });
});

describe('how a switch ended', () => {
  const [switched = '', , waiting = '', , failed = '', modelOnly = ''] = LINES;
  const closed = LINES.at(-1) ?? '';
  const ended = (...lines: string[]) => {
    const item = call(answer(lines));
    return { none: hasSwitchedNone(item), part: hasSwitchedInPart(item) };
  };

  it('tells one that did nothing, one that did not do it all, and the rest', () => {
    expect(ended(failed, closed)).toEqual({ none: true, part: true });
    expect(ended(switched, failed)).toEqual({ none: false, part: true });
    expect(ended(switched, modelOnly)).toEqual({ none: false, part: true });
    expect(ended(switched, waiting)).toEqual({ none: false, part: false });
    // Nobody can tell from it.
    expect(ended('Done.')).toEqual({ none: false, part: true });
  });

  it('leaves every other tool alone', () => {
    const other = { ...call(answer([failed])), tool: 'mcp__cm__list_sessions' };
    expect([hasSwitchedNone(other), hasSwitchedInPart(other)]).toEqual([false, false]);
  });
});

describe('what a switch was asked for', () => {
  it('counts the sub-sessions it names, each once, and none where it means all of them', () => {
    expect(switchAsk({ sessions: ['a', 'b', 'a'], model: 'opus', effort: 'xhigh' })).toEqual({
      count: 2,
      model: 'opus',
      effort: 'xhigh',
    });
    expect(switchAsk({ effort: ' Extra ' })).toEqual({ count: 0, model: '', effort: 'extra' });
  });

  it('is nothing where the input is not there yet, or not one', () => {
    for (const input of [undefined, null, 'opus', [], { sessions: 'a', model: 3, effort: null }]) {
      expect(switchAsk(input)).toEqual({ count: 0, model: '', effort: '' });
    }
  });
});

describe('why nothing was switched', () => {
  it.each([
    ['the person did not ask for it in the message this turn began with.', 'notAsked', ''],
    ['only the main conversation can switch its sub-sessions.', 'notMain', ''],
    ['this conversation has no open sub-sessions. One that is closed goes on.', 'noneOpen', ''],
    ['the chat view could not reach the sub-sessions.', 'noReach', ''],
    ['name a model, an effort or both, and the sub-sessions by the ids', 'nothing', ''],
    ['the model menu here has no "gpt". It has "opus" (Opus 5.6).', 'noModel', 'gpt'],
    ['"huge" is no effort the models here take. They take low, high.', 'noEffort', 'huge'],
  ])('knows: %s', (why, kind, name) => {
    const output = `Not switched: ${why}`;
    expect(switchRefusal(output)).toEqual({ kind, name });
    expect(isSwitchRefused(call(output, 'error'))).toBe(true);
    // An answer that is no error is not taken for a refusal, whatever it quotes.
    expect(isSwitchRefused(call(output))).toBe(false);
  });

  it('has no words of its own for any other reason', () => {
    expect(switchRefusal('Not switched: the moon is full.')).toBeNull();
    expect(isSwitchRefused(call('Not switched: the moon is full.', 'error'))).toBe(true);
    expect(switchRefusal('Claude Manager is not running.')).toBeNull();
    expect(isSwitchRefused(call('Claude Manager is not running.', 'error'))).toBe(false);
  });
});
