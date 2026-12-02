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
