import type { On } from 'claude-code';
import { type Engine, expect, mock, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

const NOTE = 'The turn was interrupted for this message.';

function turns(on: On) {
  on('turn.start', (_, e) => ({ turnId: e.turnId }));
}

const FOLDED =
  '<system-reminder>\nThe user sent a new message while you were working:\nUse Postgres\n</system-reminder>';

/** The CLI folds what was typed while it worked into the running turn: 2.1.333's own row. */
function fold($: Engine, words: string, name = 'queued_command', agentId?: string) {
  return $.session.append({
    message: {
      type: 'attachment',
      name,
      role: 'user',
      content: [{ type: 'text', text: words }],
    },
    door: 'delivery',
    origin: { kind: 'composer' },
    uuid: 'row-1',
    ...(agentId === undefined ? {} : { agentId }),
  });
}

test('a prompt folded into the running turn is told as read', async ($, on) => {
  const view = bridge(on);

  await view.open($);
  await fold($, FOLDED);

  expect(await view.sent('user_read')).toEqual([{ kind: 'user_read', text: FOLDED }]);
  expect(await view.sent('user', 'user_ref')).toEqual([]);
  await view.close();
});

test('a turn’s own prompt is told as read too', async ($, on) => {
  const view = bridge(on);

  await view.open($);
  await $.session.append({
    message: { type: 'user', role: 'user', content: [{ type: 'text', text: 'Use Postgres' }] },
    door: 'prompt',
    origin: { kind: 'composer' },
    uuid: 'row-1',
  });

  expect(await view.sent('user_read')).toEqual([{ kind: 'user_read', text: 'Use Postgres' }]);
  await view.close();
});

test('other attachments, subagents’ rows and notifications are not', async ($, on) => {
  const view = bridge(on);

  await view.open($);
  await fold($, 'a memory', 'nested_memory');
  await fold($, 'for an agent', 'queued_command', 'a1');
  await $.session.append({
    message: {
      type: 'attachment',
      name: 'queued_command',
      role: 'user',
      content: [{ type: 'text', text: '<task-notification></task-notification>' }],
    },
    door: 'delivery',
    origin: { kind: 'task-notification' },
    uuid: 'row-9',
  });

  expect(await view.sent('user_read')).toEqual([]);
  await view.close();
});

test('an abort’s note goes to the model once, before the next turn starts', async ($, on) => {
  const view = bridge(on);
  turns(on);
  const rows = mock.session(on);
  on('turn.abort', () => ({ value: undefined }));

  await view.open($);
  await $.turn.start({ text: 'Hello.', turnId: 't1' });
  await view.command({ type: 'abort', note: NOTE });
  const noted = [
    expect.objectContaining({ type: 'user', content: [{ type: 'text', text: NOTE }] }),
  ];
  expect(rows.appended().map((row) => row.message)).toEqual(noted);

  await $.turn.start({ text: 'Use Postgres', turnId: 't2' });
  await view.command({ type: 'abort' });
  expect(rows.appended().map((row) => row.message)).toEqual(noted);
  await view.close();
});

test('an abort for a turn that is over leaves the one that runs alone', async ($, on) => {
  const view = bridge(on);
  turns(on);
  const rows = mock.session(on);
  const aborted: string[] = [];
  on('turn.abort', (_, e) => {
    aborted.push(e.turnId);
    return { value: undefined };
  });

  await view.open($);
  await $.turn.start({ text: 'Use Postgres', turnId: 't2' });
  await view.command({ type: 'abort', note: NOTE, turn: 't1' });
  expect([aborted, rows.appended()]).toEqual([[], []]);
  await view.command({ type: 'abort', note: NOTE, turn: 't2' });
  expect(aborted).toEqual(['t2']);
  expect(rows.appended()).toHaveLength(1);
  await view.close();
});

test('a turn that had ended by itself gets no note', async ($, on) => {
  const view = bridge(on);
  turns(on);
  const rows = mock.session(on);
  on('turn.abort', () => {
    throw new Error('no such turn');
  });

  await view.open($);
  await $.turn.start({ text: 'Hello.', turnId: 't1' });
  await view.command({ type: 'abort', note: NOTE });

  expect(rows.appended()).toEqual([]);
  await view.close();
});

test('compaction is told as it begins and ends', async ($, on) => {
  const view = bridge(on);
  on('classic.PreCompact', () => ({}));
  on('classic.PostCompact', () => ({}));

  await view.open($);
  await $.classic.PreCompact({ trigger: 'auto', custom_instructions: null });
  await $.classic.PostCompact({ trigger: 'auto', compact_summary: 'So far.' });

  expect(await view.sent('compact')).toEqual([
    { kind: 'compact', isOn: true },
    { kind: 'compact', isOn: false },
  ]);
  await view.close();
});

test('a prompt says where it came from, the app’s own apart from a plugin’s', async ($, on) => {
  const view = bridge(on);
  on('prompt.submit', (_, e) => ({ text: e.text }));
  const origins = [
    { kind: 'composer' },
    { kind: 'plugin', plugin: 'cm', asUser: true },
    { kind: 'plugin', plugin: 'other', asUser: false },
  ];

  await view.open($);
  for (const origin of origins) {
    await $.prompt.submit({ text: 'Hello.', wait: false, origin: origin as never });
  }
  const sent = (await view.sent('user')).map((event) => event.origin);
  expect(sent).toEqual(['composer', 'plugin_user', 'plugin']);
  await view.close();
});
