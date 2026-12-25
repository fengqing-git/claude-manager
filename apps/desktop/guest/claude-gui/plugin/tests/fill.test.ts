import type { On, PromptFillResult } from 'claude-code';
import { expect, test } from 'claude-code/testing';
import { filledAnswer } from '../hooks/commands.ts';
import { bridge } from './bridge.ts';

const TEXT = '看 @src/auth.rs ';
/** Whether the box holds these words. */
const LOOK = {
  type: 'fill_prompt',
  requestId: 'p-1',
  text: 'Fix it',
  mode: 'replace',
  over: 'Fix it',
};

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

test('a fill never goes over what the person typed in the terminal, nor beside it', async ($, on) => {
  const view = bridge(on);
  const terminal = box(on, 'half a thought [Image #1] ', { isFilled: true });

  await view.open($);
  await view.command({ type: 'fill_prompt', requestId: 'p-1', text: TEXT, mode: 'replace' });
  await view.command({ type: 'fill_prompt', requestId: 'p-2', text: ` ${TEXT}`, mode: 'append' });

  expect((await view.sent('prompt_filled')).map((answer) => answer.refusal)).toEqual([
    'draft',
    'draft',
  ]);
  expect(terminal.fills).toEqual([]);
  await view.close();
});

test('an append goes behind the app’s images', async ($, on) => {
  const view = bridge(on);
  const terminal = box(on, '[Image #1] [Image #2] ', { isFilled: true });

  await view.open($);
  await view.command({ type: 'fill_prompt', requestId: 'p-1', text: ` ${TEXT}`, mode: 'append' });

  expect((await view.sent('prompt_filled'))[0]?.isFilled).toBe(true);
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
  // Written anew they could come after the Enter they were looked at for.
  expect(terminal.fills).toEqual([
    { text: ' ', mode: 'append' },
    { text: '', mode: 'replace' },
  ]);
  await view.close();
});

test('words that end in a space already are not touched, and a dialog in front is told', async ($, on) => {
  const view = bridge(on);
  const terminal = box(on, 'Fix it ', { isFilled: true });

  await view.open($);
  await view.command(LOOK);
  terminal.answer({ isFilled: false, refusal: 'dialog' });
  await view.command({ ...LOOK, requestId: 'p-2' });

  expect((await view.sent('prompt_filled')).map((answer) => answer.isFilled)).toEqual([
    true,
    false,
  ]);
  expect(terminal.fills).toEqual([
    { text: '', mode: 'append' },
    { text: '', mode: 'append' },
  ]);
  await view.close();
});

/** Words, and how the box shows them once they went in. */
for (const [name, over, draft] of [
  ['without what nobody sees', 'on\u200be \u200dtwo\u2066\ufeff', 'one two '],
  ['with a joiner it kept', '👩\u200d💻 at work', '👩\u200d💻 at work '],
  [
    'cut, being long',
    `${'begin '.repeat(1000)}${'finish '.repeat(1000)}`,
    `[Image #1] ${'begin '.repeat(80)}beg[...Truncated text #1 +0 lines...]ish ${'finish '.repeat(70)}`,
  ],
] as const) {
  test(`words are known in the box ${name}`, async ($, on) => {
    const view = bridge(on);
    const terminal = box(on, draft, { isFilled: true });

    await view.open($);
    await view.command({ ...LOOK, text: over, over });
    await view.command({ ...LOOK, requestId: 'p-2', text: ' ', over });

    expect((await view.sent('prompt_filled')).map((answer) => answer.isFilled)).toEqual([
      true,
      true,
    ]);
    expect(terminal.fills.at(-1)).toEqual({ text: '', mode: 'replace' });
    await view.close();
  });
}

/** What the box shows cut is told by its beginning and its end, and by being cut. */
for (const [draft, over] of [
  ['begin[...Truncated text #1 +0 lines...]more', 'begin and the end'],
  ['start[...Truncated text #1 +0 lines...]end', 'begin and the end'],
  ['begin and[...Truncated text #1 +0 lines...]and the end', 'begin and the end'],
  ['[...Truncated text #1 +0 lines...]', 'begin and the end'],
  ['begin and more, and the end', 'begin and the end'],
] as const) {
  test(`other words are not taken for a cut message: ${draft}`, async ($, on) => {
    const view = bridge(on);
    const terminal = box(on, draft, { isFilled: true });

    await view.open($);
    await view.command({ ...LOOK, text: ' ', over });

    expect((await view.sent('prompt_filled'))[0]?.refusal).toBe('draft');
    expect(terminal.fills).toEqual([]);
    await view.close();
  });
}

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

test('words asked for behind an image are not there while the image stands alone', async ($, on) => {
  const view = bridge(on);
  const terminal = box(on, '[Image #1] ', { isFilled: true });

  await view.open($);
  await view.command({ ...LOOK, mode: 'append' });
  await view.command({ ...LOOK, requestId: 'p-2' });

  expect((await view.sent('prompt_filled')).map((answer) => answer.refusal)).toEqual([
    'absent',
    // A text alone goes over nobody's picture.
    'draft',
  ]);
  expect(terminal.fills).toEqual([]);
  await view.close();
});

/** What the box is left with after words were pasted into it, and what is said of it. */
for (const [draft, kept] of [
  ['Fix it', { text: ' ', mode: 'append' }],
  ['Fix it Fix it', { text: 'Fix it ', mode: 'replace' }],
  ['Fix  it [Pasted text #2 +7 lines]', { text: 'Fix  it ', mode: 'replace' }],
  ['[Image #1] Fix it Fix it', { text: '[Image #1] Fix it ', mode: 'replace' }],
  ['[Image #1][Pasted text #3]', { text: ' ', mode: 'append' }],
  ['Fix it Fix it Fix it', null],
  ['Fix it and more', null],
  ['Fix it [Pasted text #2] more', null],
] as const) {
  test(`words pasted since stand in the box once: ${draft}`, async ($, on) => {
    const view = bridge(on);
    const terminal = box(on, draft, { isFilled: true });

    await view.open($);
    await view.command({ ...LOOK, isPasted: true });
    expect(await view.sent('prompt_filled')).toEqual([]);
    // A paste takes a moment to show.
    await view.clock.advance(500);
    await view.command({ ...LOOK, requestId: 'p-2', text: ' ', isPasted: true });
    await view.clock.advance(500);

    const refusal = kept ? null : 'draft';
    expect((await view.sent('prompt_filled')).map((answer) => answer.refusal)).toEqual([
      refusal,
      refusal,
    ]);
    expect(terminal.fills).toEqual(kept ? [kept, { text: '', mode: 'replace' }] : []);
    await view.close();
  });
}

test('a paste is nobody else’s to take for the words asked about', async ($, on) => {
  const view = bridge(on);
  const terminal = box(on, '[Pasted text #1 +7 lines]', { isFilled: true });

  await view.open($);
  await view.command(LOOK);
  await view.command({ ...LOOK, requestId: 'p-2', text: ' ' });

  expect((await view.sent('prompt_filled')).map((answer) => answer.refusal)).toEqual([
    'draft',
    'draft',
  ]);
  expect(terminal.fills).toEqual([]);
  await view.close();
});

test('what is asked about the box is done in its order, and what hangs holds it up only so long', async ($, on) => {
  const view = bridge(on);
  const done: string[] = [];
  let holds = 30_000;
  on('prompt.read', () => ({ value: { text: '', cursor: 0 } }));
  on('prompt.fill', async (_, e) => {
    await view.clock.sleep(holds);
    done.push(e.text);
    return { isFilled: true };
  });
  // The next one comes 20 s later.
  const fill = { type: 'fill_prompt', mode: 'append' };

  await view.open($);
  await view.command({ ...fill, requestId: 'p-1', text: 'one' });
  holds = 0;
  await view.command({ ...fill, requestId: 'p-2', text: 'two' });
  expect(done).toEqual([]);
  await view.clock.advance(10_000);
  expect(done).toEqual(['one', 'two']);

  holds = 60_000;
  await view.command({ ...fill, requestId: 'p-3', text: 'three' });
  holds = 0;
  await view.command({ ...fill, requestId: 'p-4', text: 'four' });
  expect(done).toEqual(['one', 'two']);
  await view.clock.advance(15_000);
  expect(done).toEqual(['one', 'two', 'four']);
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
