import { expect, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

const LIMIT = 2_000_000;

function prompt(text: string) {
  return { text, wait: false, origin: { kind: 'composer' as const } };
}

function bytesOf(value: unknown): number {
  return new TextEncoder().encode(JSON.stringify(value)).length;
}

test('events waiting together go out in calls of at most 2 000 000 characters, all in order', async ($, on) => {
  const view = bridge(on);
  on('prompt.submit', (_, e) => ({ text: e.text }));
  const texts = ['a', 'b', 'c', 'd'].map((letter) => letter.repeat(800_000));

  // The first call, with the directory, is held while the prompts wait behind it.
  view.hold();
  await view.open($);
  for (const text of texts) await $.prompt.submit(prompt(text));
  await view.release();
  const batches = await view.batches();

  expect(batches.map((batch) => batch.map((event) => event.kind))).toEqual([
    ['cwd'],
    ['user', 'user'],
    ['user', 'user'],
  ]);
  expect(batches.every((batch) => JSON.stringify(batch).length <= LIMIT)).toBe(true);
  expect((await view.sent('user')).map((event) => event.text)).toEqual(texts);
  await view.close();
});

test('a call is weighed in bytes, as the bridge reads it, and holds one event at least', async ($, on) => {
  const view = bridge(on);
  on('prompt.submit', (_, e) => ({ text: e.text }));
  // Three bytes each in UTF-8: 800 000 of them pass the bound alone, two runs of 400 000 together,
  // though in characters all four would fit in one call.
  const texts = ['長'.repeat(800_000), '中'.repeat(400_000), '文'.repeat(400_000), '字'];

  view.hold();
  await view.open($);
  for (const text of texts) await $.prompt.submit(prompt(text));
  await view.release();
  const batches = await view.batches();

  expect(batches.map((batch) => batch.length)).toEqual([1, 1, 1, 2]);
  expect(bytesOf(batches[1])).toBeGreaterThan(LIMIT);
  expect(batches.slice(2).every((batch) => bytesOf(batch) <= LIMIT)).toBe(true);
  expect((await view.sent('user')).map((event) => event.text)).toEqual(texts);
  await view.close();
});

test('no call carries more than 256 events', async ($, on) => {
  const view = bridge(on);
  on('prompt.submit', (_, e) => ({ text: e.text }));

  view.hold();
  await view.open($);
  for (let index = 0; index < 300; index += 1) await $.prompt.submit(prompt(`p${index}`));
  await view.release();
  const batches = await view.batches();

  expect(batches.map((batch) => batch.length)).toEqual([1, 256, 44]);
  await view.close();
});

test('a bridge that stops answering for a while is waited out, not given up', async ($, on) => {
  const view = bridge(on);
  const entered: string[] = [];
  on('prompt.submit', (_, e) => {
    entered.push(e.text);
    return { text: e.text };
  });

  await view.open($);
  // A minute of failed polls, as when Linux stalls under load: far past the five tries it took
  // before the link was given up for good.
  await view.stall(60_000);
  await view.command({ type: 'submit', text: 'Still here?' });
  await $.prompt.submit(prompt('And the view hears this?'));

  expect(entered).toEqual(['Still here?', 'And the view hears this?']);
  expect((await view.sent('user')).map((event) => event.text)).toEqual([
    'And the view hears this?',
  ]);
  await view.close();
});

test('a bridge that has ended is given up within about a second, and nothing calls it after', async ($, on) => {
  const view = bridge(on);
  on('prompt.submit', (_, e) => ({ text: e.text }));

  await view.open($);
  // The poll under way when it ends comes back; the ones after reach no socket.
  await view.clock.advance(20_000);
  view.end();
  const before = view.calls();
  await view.clock.advance(20_000 + 1500);
  const after = view.calls();
  await $.prompt.submit(prompt('Typed in the terminal'));
  await view.clock.advance(10 * 60_000);

  expect(after - before).toBeLessThanOrEqual(5);
  expect(view.calls()).toBe(after);
});

test('events that reached no bridge go again once it answers, none of them counted lost', async ($, on) => {
  const view = bridge(on);
  on('prompt.submit', (_, e) => ({ text: e.text }));

  await view.open($);
  await view.sent('cwd');
  view.end();
  await $.prompt.submit(prompt('Said while the socket was away'));
  await view.clock.advance(300);
  view.back();
  await view.clock.advance(300);

  expect((await view.sent('user')).map((event) => event.text)).toEqual([
    'Said while the socket was away',
  ]);
  expect(await view.sent('gap')).toEqual([]);
  await view.close();
});

test('events a bridge may have taken are not sent twice: the view hears how many it lost', async ($, on) => {
  const view = bridge(on);
  on('prompt.submit', (_, e) => ({ text: e.text }));

  await view.open($);
  await view.sent('cwd');
  view.refuseEvents(2);
  await $.prompt.submit(prompt('first'));
  await view.clock.advance(300);
  await $.prompt.submit(prompt('second'));
  await view.clock.advance(300);
  await $.prompt.submit(prompt('third'));
  await view.clock.advance(300);

  expect((await view.sent('user')).map((event) => event.text)).toEqual(['third']);
  expect((await view.sent('gap')).map((event) => event.lost)).toEqual([2]);
  await view.close();
});
