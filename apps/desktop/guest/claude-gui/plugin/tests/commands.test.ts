import { expect, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

test('a prompt from the view that the session drops is told as not sent', async ($, on) => {
  const view = bridge(on);
  on('prompt.submit', () => ({ drop: `A Stop hook refused it. ${'x'.repeat(400)}` }));

  await view.open($);
  await view.command({ type: 'submit', text: 'Run the tests.' });
  const [notice] = await view.sent('notice');

  expect(notice).toMatchObject({ kind: 'notice', code: 'submit_failed' });
  expect(notice?.detail).toBe(`A Stop hook refused it. ${'x'.repeat(400)}`.slice(0, 300));
  await view.close();
});

test('a prompt from the view that the session takes is told nothing of', async ($, on) => {
  const view = bridge(on);
  const entered: string[] = [];
  on('prompt.submit', (_, e) => {
    entered.push(e.text);
    return { text: e.text };
  });

  await view.open($);
  await view.command({ type: 'submit', text: 'Run the tests.' });

  expect(entered).toEqual(['Run the tests.']);
  expect(await view.sent('notice')).toEqual([]);
  await view.close();
});

test('a prompt from the view whose call fails is told as not sent', async ($, on) => {
  // Nothing beneath answers `prompt.submit`, so the plugin's call rejects.
  const view = bridge(on);

  await view.open($);
  await view.command({ type: 'submit', text: 'Run the tests.' });

  expect(await view.sent('notice')).toEqual([
    expect.objectContaining({ kind: 'notice', code: 'submit_failed' }),
  ]);
  await view.close();
});
