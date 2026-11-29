import type { On } from 'claude-code';
import { expect, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

/** The terminal's box beneath the plugin: it shows a suggestion when `isShown` says it can. */
function box(on: On, isShown: boolean) {
  const shown: string[] = [];
  on('prompt.suggest', (_, e) => {
    if (isShown) shown.push(e.text);
    return { isShown };
  });
  return { shown: () => shown };
}

test('a suggestion the terminal shows goes to the view as one line', async ($, on) => {
  const view = bridge(on);
  const terminal = box(on, true);

  await view.open($);
  const result = await $.prompt.suggest({ text: '  run the tests\nyou just wrote ' });

  expect(result).toEqual({ isShown: true });
  expect(terminal.shown()).toEqual(['  run the tests\nyou just wrote ']);
  expect(await view.sent('suggestion')).toEqual([
    { kind: 'suggestion', text: 'run the tests you just wrote' },
  ]);
  await view.close();
});

test('a suggestion the terminal does not show is not offered in the view', async ($, on) => {
  const view = bridge(on);
  box(on, false);

  await view.open($);
  const result = await $.prompt.suggest({ text: 'run the tests' });

  expect(result).toEqual({ isShown: false });
  expect(await view.sent('suggestion')).toEqual([]);
  await view.close();
});

test('blank texts and the stand-ins older CLIs showed for none are not offered', async ($, on) => {
  const view = bridge(on);
  box(on, true);

  await view.open($);
  for (const text of [' \n ', '_(no suggestion)_', '<signal type="empty" />']) {
    await $.prompt.suggest({ text });
  }
  await $.prompt.suggest({ text: 'x'.repeat(800) });

  const sent = await view.sent('suggestion');
  expect(sent).toHaveLength(1);
  expect(String(sent[0]?.text)).toHaveLength(500);
  await view.close();
});

test('once the bridge is gone a suggestion passes through untouched', async ($, on) => {
  const view = bridge(on);
  const terminal = box(on, true);

  await view.open($);
  await view.close();
  const result = await $.prompt.suggest({ text: 'run the tests' });

  expect(result).toEqual({ isShown: true });
  expect(terminal.shown()).toEqual(['run the tests']);
  expect(await view.sent('suggestion')).toEqual([]);
});
