import type { On, PromptFillResult } from 'claude-code';
import { expect, test } from 'claude-code/testing';
import { filledAnswer } from '../hooks/commands.ts';
import { bridge } from './bridge.ts';

const TEXT = '看 @src/auth.rs ';

/**
 * The terminal's box beneath the plugin: the draft it holds, and how it answers a fill. Without
 * an answer nothing beneath answers `prompt.fill`, and the plugin's call rejects.
 */
function box(on: On, draft: string, answer?: PromptFillResult) {
  const fills: { text: string; mode: string }[] = [];
  let given = answer;
  on('prompt.read', () => ({ value: { text: draft, cursor: draft.length } }));
  if (answer) {
    on('prompt.fill', (_, e) => {
      fills.push({ text: e.text, mode: e.mode });
      return given ?? { isFilled: true };
    });
  }
  return {
    fills,
    answer: (next: PromptFillResult) => {
      given = next;
    },
  };
}

test('a fill the box takes is told as filled', async ($, on) => {
  const view = bridge(on);
  const terminal = box(on, '', { isFilled: true });

  await view.open($);
  await view.command({ type: 'fill_prompt', requestId: 'p-1', text: TEXT, mode: 'replace' });

  expect(await view.sent('prompt_filled')).toEqual([
    { kind: 'prompt_filled', requestId: 'p-1', isFilled: true, refusal: null },
  ]);
  expect(terminal.fills).toEqual([{ text: TEXT, mode: 'replace' }]);
  await view.close();
});

test('a fill a hook keeps out is told as unknown, whatever reason the hook wrote', async ($, on) => {
  const view = bridge(on);
  // The site strips a cause a hook writes itself: only the engine's own reaches the plugin.
  const terminal = box(on, '', { isFilled: false, refusal: 'dialog' });

  await view.open($);
  await view.command({ type: 'fill_prompt', requestId: 'p-1', text: TEXT, mode: 'replace' });
  terminal.answer({ isFilled: false });
  await view.command({ type: 'fill_prompt', requestId: 'p-2', text: TEXT, mode: 'append' });

  expect(await view.sent('prompt_filled')).toEqual([
    { kind: 'prompt_filled', requestId: 'p-1', isFilled: false, refusal: 'unknown' },
    { kind: 'prompt_filled', requestId: 'p-2', isFilled: false, refusal: 'unknown' },
  ]);
  expect(terminal.fills).toEqual([
    { text: TEXT, mode: 'replace' },
    { text: TEXT, mode: 'append' },
  ]);
  await view.close();
});

test('the engine’s own reasons for keeping a fill out reach the view as they are', () => {
  expect(filledAnswer({ isFilled: false, refusal: 'dialog' })).toEqual({
    isFilled: false,
    refusal: 'dialog',
  });
  expect(filledAnswer({ isFilled: false, refusal: 'no_composer' })).toEqual({
    isFilled: false,
    refusal: 'no_composer',
  });
  expect(filledAnswer({ isFilled: false })).toEqual({ isFilled: false, refusal: 'unknown' });
  expect(filledAnswer({ isFilled: true, refusal: 'dialog' })).toEqual({
    isFilled: true,
    refusal: null,
  });
});

test('a replace never goes over what the person typed in the terminal, an append does', async ($, on) => {
  const view = bridge(on);
  const terminal = box(on, 'half a thought', { isFilled: true });

  await view.open($);
  await view.command({ type: 'fill_prompt', requestId: 'p-1', text: TEXT, mode: 'replace' });
  await view.command({ type: 'fill_prompt', requestId: 'p-2', text: ` ${TEXT}`, mode: 'append' });

  expect(await view.sent('prompt_filled')).toEqual([
    { kind: 'prompt_filled', requestId: 'p-1', isFilled: false, refusal: 'draft' },
    { kind: 'prompt_filled', requestId: 'p-2', isFilled: true, refusal: null },
  ]);
  expect(terminal.fills).toEqual([{ text: ` ${TEXT}`, mode: 'append' }]);
  await view.close();
});

test('a draft of blanks is no draft', async ($, on) => {
  const view = bridge(on);
  const terminal = box(on, ' \n\t', { isFilled: true });

  await view.open($);
  await view.command({ type: 'fill_prompt', requestId: 'p-1', text: TEXT, mode: 'replace' });

  expect((await view.sent('prompt_filled'))[0]?.isFilled).toBe(true);
  expect(terminal.fills).toHaveLength(1);
  await view.close();
});

test('words the box gave back stay as they are, and are ready for Enter', async ($, on) => {
  const view = bridge(on);
  const terminal = box(on, 'Fix  it\n[Image #1]\nand the docs', { isFilled: true });
  const over = 'Fix it\nand the docs';

  await view.open($);
  await view.command({ type: 'fill_prompt', requestId: 'p-1', text: over, mode: 'replace', over });
  await view.command({ type: 'fill_prompt', requestId: 'p-2', text: ' ', mode: 'replace', over });

  expect(await view.sent('prompt_filled')).toEqual([
    { kind: 'prompt_filled', requestId: 'p-1', isFilled: true, refusal: null },
    { kind: 'prompt_filled', requestId: 'p-2', isFilled: true, refusal: null },
  ]);
  expect(terminal.fills).toEqual([
    { text: 'Fix  it\n[Image #1]\nand the docs ', mode: 'replace' },
    { text: '', mode: 'replace' },
  ]);
  await view.close();
});

const LOOK = {
  type: 'fill_prompt',
  requestId: 'p-1',
  text: 'Fix it',
  mode: 'replace',
  over: 'Fix it',
};

test('a box that holds other words is not touched', async ($, on) => {
  const view = bridge(on);
  const terminal = box(on, 'half a thought', { isFilled: true });

  await view.open($);
  await view.command(LOOK);

  expect(await view.sent('prompt_filled')).toEqual([
    { kind: 'prompt_filled', requestId: 'p-1', isFilled: false, refusal: 'draft' },
  ]);
  expect(terminal.fills).toEqual([]);
  await view.close();
});

test('an empty box is told as one that does not hold them', async ($, on) => {
  const view = bridge(on);
  const terminal = box(on, ' \n', { isFilled: true });

  await view.open($);
  await view.command(LOOK);

  expect(await view.sent('prompt_filled')).toEqual([
    { kind: 'prompt_filled', requestId: 'p-1', isFilled: false, refusal: 'absent' },
  ]);
  expect(terminal.fills).toEqual([]);
  await view.close();
});

test('a fill whose call fails is told as unknown', async ($, on) => {
  const view = bridge(on);
  box(on, '');

  await view.open($);
  await view.command({ type: 'fill_prompt', requestId: 'p-1', text: TEXT, mode: 'replace' });

  expect(await view.sent('prompt_filled')).toEqual([
    { kind: 'prompt_filled', requestId: 'p-1', isFilled: false, refusal: 'unknown' },
  ]);
  await view.close();
});

test('a fill without its request or with another mode is not acted on', async ($, on) => {
  const view = bridge(on);
  const terminal = box(on, '', { isFilled: true });

  await view.open($);
  await view.command({ type: 'fill_prompt', requestId: 'p-1', text: TEXT, mode: 'insert' });
  await view.command({ type: 'fill_prompt', text: TEXT, mode: 'replace' });
  await view.command({ type: 'fill_prompt', requestId: 'p-3', mode: 'replace' });

  expect(await view.sent('prompt_filled')).toEqual([]);
  expect(terminal.fills).toEqual([]);
  await view.close();
});

test('a fill the terminal holds up never holds up an abort after it', async ($, on) => {
  const view = bridge(on);
  const aborted: string[] = [];
  on('prompt.read', () => ({ value: { text: '', cursor: 0 } }));
  on('prompt.fill', async () => {
    await view.clock.sleep(60_000);
    return { isFilled: true };
  });
  on('turn.start', (_, e) => ({ turnId: e.turnId }));
  on('turn.abort', (_, e) => {
    aborted.push(e.turnId);
    return { value: undefined };
  });

  await view.open($);
  await $.turn.start({ text: 'Hello.', turnId: 't1' });
  await view.command({ type: 'fill_prompt', requestId: 'p-1', text: TEXT, mode: 'replace' });
  await view.command({ type: 'abort' });

  expect(aborted).toEqual(['t1']);
  expect(await view.sent('prompt_filled')).toEqual([]);
  await view.clock.advance(60_000);
  expect((await view.sent('prompt_filled'))[0]?.isFilled).toBe(true);
  await view.close();
});
