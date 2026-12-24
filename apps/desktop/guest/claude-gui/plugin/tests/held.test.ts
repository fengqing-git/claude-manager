import type { On } from 'claude-code';
import { type Engine, expect, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

const NEWS = '[Crew] Fix the redirect:\n  done';

/** The turns the plugin ended. */
function turns(on: On): string[] {
  const ended: string[] = [];
  on('turn.start', (_, e) => ({ turnId: e.turnId }));
  on('turn.complete', (_, e) => ({ text: e.answer ?? '' }));
  on('turn.abort', (_, e) => {
    ended.push(e.turnId ?? '');
    return { value: undefined };
  });
  return ended;
}

function row(text: string, isFolded: boolean) {
  return {
    message: isFolded
      ? {
          type: 'attachment' as const,
          name: 'queued_command',
          role: 'user' as const,
          content: [{ type: 'text' as const, text }],
        }
      : {
          type: 'user' as const,
          role: 'user' as const,
          content: [{ type: 'text' as const, text }],
        },
    door: isFolded ? ('delivery' as const) : ('prompt' as const),
    origin: { kind: 'composer' as const },
    uuid: 'row-1',
  };
}

async function end($: Engine, turnId: string, reason: 'aborted' | 'answer') {
  await $.turn.complete({
    turnId,
    reason,
    answer: '',
    durationMs: 1,
    isAborted: reason === 'aborted',
  });
}

test('after a stop the app’s own words start no turn', async ($, on) => {
  const view = bridge(on);
  const ended = turns(on);

  await view.open($);
  await $.turn.start({ text: 'Hello.', turnId: 't1' });
  await view.command({ type: 'own_words', text: NEWS });
  await end($, 't1', 'aborted');
  await $.session.append(row('[Crew] Fix the redirect: done', false));
  await $.turn.start({ text: NEWS, turnId: 't2' });
  expect(ended).toEqual(['t2']);

  await end($, 't2', 'aborted');
  await $.session.append(row('And now?', false));
  await $.turn.start({ text: 'And now?', turnId: 't3' });
  expect(ended).toEqual(['t2']);
  await view.close();
});

test('with the person’s words in it the turn goes on', async ($, on) => {
  const view = bridge(on);
  const ended = turns(on);

  await view.open($);
  await $.turn.start({ text: 'Hello.', turnId: 't1' });
  await view.command({ type: 'own_words', text: NEWS });
  // Esc: the rows come before the turn's end.
  await $.session.append(row(NEWS, false));
  await $.session.append(row('Wait, use Postgres', false));
  await end($, 't1', 'aborted');
  await $.turn.start({ text: 'Wait, use Postgres', turnId: 't2' });

  expect(ended).toEqual([]);
  await view.close();
});

test('a turn that ended by itself, and words read in it, are followed as ever', async ($, on) => {
  const view = bridge(on);
  const ended = turns(on);

  await view.open($);
  await $.turn.start({ text: 'Hello.', turnId: 't1' });
  await view.command({ type: 'own_words', text: NEWS });
  await end($, 't1', 'answer');
  await $.session.append(row(NEWS, false));
  await $.turn.start({ text: NEWS, turnId: 't2' });

  await view.command({ type: 'own_words', text: NEWS });
  await $.session.append(row(`While you were working:\n${NEWS}`, true));
  await end($, 't2', 'aborted');
  await $.session.append(row(NEWS, false));
  await $.turn.start({ text: NEWS, turnId: 't3' });

  expect(ended).toEqual([]);
  await view.close();
});

/** The row of a prompt that Claude Code took off its queue, and the turn it begins. */
async function begin($: Engine, text: string, turnId: string) {
  await $.session.append(row(text, false));
  await $.turn.start({ text, turnId });
}

/** The row Claude Code keeps of a person's stop. */
function stopRow(text = '[Request interrupted by user]') {
  return { ...row(text, false), door: 'note' as const, origin: { kind: 'engine' as const } };
}

test('a turn Claude Code cut short is no stop: the next goes on with the app’s words', async ($, on) => {
  const view = bridge(on, { cli: '2.1.357' });
  const ended = turns(on);

  await view.open($);
  await begin($, 'First news', 't1');
  await view.command({ type: 'own_words', text: NEWS });
  await end($, 't1', 'aborted');
  await begin($, NEWS, 't2');
  await end($, 't2', 'answer');

  expect(ended).toEqual([]);
  expect(await view.sent('turn_end')).toEqual([
    { kind: 'turn_end', turn: 't1', reason: 'aborted', detail: '', isCut: true, durationMs: 1 },
    { kind: 'turn_end', turn: 't2', reason: 'answer', detail: '', durationMs: 1 },
  ]);
  await view.close();
});

for (const text of [
  '[Request interrupted by user]',
  '[Request interrupted by user for tool use]',
]) {
  test(`after ${text} the app’s own words start no turn`, async ($, on) => {
    const view = bridge(on, { cli: '2.1.357' });
    const ended = turns(on);

    await view.open($);
    await begin($, 'Hello.', 't1');
    await view.command({ type: 'own_words', text: NEWS });
    await $.session.append(stopRow(text));
    await end($, 't1', 'aborted');
    await begin($, NEWS, 't2');
    expect(ended).toEqual(['t2']);
    await end($, 't2', 'aborted');

    // Neither the stop nor the turn it kept from asking was a cut of Claude Code's.
    const told = await view.sent('turn_end');
    expect(told.map((end) => end.isCut)).toEqual([undefined, undefined]);
    await begin($, 'And now?', 't3');
    expect(ended).toEqual(['t2']);
    await view.close();
  });
}

test('after a stop from the view the app’s own words start no turn', async ($, on) => {
  const view = bridge(on, { cli: '2.1.357' });
  const ended = turns(on);

  await view.open($);
  await begin($, 'Hello.', 't1');
  await view.command({ type: 'own_words', text: NEWS });
  await view.command({ type: 'abort' });
  expect(ended).toEqual(['t1']);
  await end($, 't1', 'aborted');
  await begin($, NEWS, 't2');

  expect(ended).toEqual(['t1', 't2']);
  const [told] = await view.sent('turn_end');
  expect(told?.isCut).toBe(undefined);
  await view.close();
});

/** Some of Claude Code begin the next turn before they tell the end of the last, or even its stop. */
for (const isRowFirst of [true, false]) {
  const order = isRowFirst ? 'before' : 'after';
  test(`a stop told ${order} the next turn began is about the one it ended`, async ($, on) => {
    const view = bridge(on, { cli: '2.1.357' });
    const ended = turns(on);

    await view.open($);
    await begin($, 'Hello.', 't1');
    if (isRowFirst) await $.session.append(stopRow());
    await begin($, 'And now?', 't2');
    if (!isRowFirst) await $.session.append(stopRow());
    await end($, 't1', 'aborted');
    await end($, 't2', 'answer');
    // No later one.
    await begin($, 'And then?', 't3');
    await view.command({ type: 'own_words', text: NEWS });
    await end($, 't3', 'aborted');
    await begin($, NEWS, 't4');

    const told = await view.sent('turn_end');
    expect(told.map((end) => end.isCut)).toEqual([undefined, undefined, true]);
    expect(ended).toEqual([]);
    await view.close();
  });
}

test('the person’s own words are no stop, whatever they say', async ($, on) => {
  const view = bridge(on, { cli: '2.1.357' });
  turns(on);

  await view.open($);
  await begin($, '[Request interrupted by user]', 't1');
  await $.session.append(row('[Request interrupted by user]', false));
  await end($, 't1', 'aborted');

  const [told] = await view.sent('turn_end');
  expect(told?.isCut).toBe(true);
  await view.close();
});

test('on a Claude Code that cuts nothing short any abort is a stop', async ($, on) => {
  const view = bridge(on, { cli: '2.1.341' });
  const ended = turns(on);

  await view.open($);
  await begin($, 'Hello.', 't1');
  await view.command({ type: 'own_words', text: NEWS });
  await end($, 't1', 'aborted');
  await begin($, NEWS, 't2');

  expect(ended).toEqual(['t2']);
  const [told] = await view.sent('turn_end');
  expect(told?.isCut).toBe(undefined);
  await view.close();
});
