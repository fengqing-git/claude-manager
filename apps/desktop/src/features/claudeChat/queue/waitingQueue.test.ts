import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { forgetChat } from '../bridgeSession';
import type { QueuedPrompt } from '../chatModel';
import { useChatStore } from '../chatStore';
import type { PendingImage } from '../composerFiles';
import { sendDraft } from '../composerSend';
import { addDraftImages, readDraft, setDraftText, useDraftStore } from '../draft/draftStore';
import {
  openChatTab,
  type PlayedBridge,
  playBridge,
  settled,
} from '../worktree/worktreeTestBridge';
import {
  deliverWaiting,
  discard,
  MAX_WAITING,
  nextBatch,
  sendNow,
  takeBack,
  takeBackAll,
} from './waitingQueue';

const terminal = vi.hoisted(() => ({ screen: '', typed: [] as string[] }));
const released = vi.hoisted(() => [] as string[]);
/** What the plugin was asked to fill the terminal's box with, and what it answers next. */
const fills = vi.hoisted(() => ({
  asked: [] as { text: string; mode: string }[],
  answers: [] as string[],
}));

vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal: (id: string) => forgetChat(id),
  readTerminalTail: () => terminal.screen,
  inputTerminal: (_id: string, data: string) => terminal.typed.push(data),
}));
vi.mock('../modelDialog', () => ({ dialogClosed: () => Promise.resolve() }));
vi.mock('../bridgeSession', async (original) => ({
  ...(await original<typeof import('../bridgeSession')>()),
  fillPrompt: async (_tabId: string, text: string, mode: string) => {
    fills.asked.push({ text, mode });
    return fills.answers.shift() ?? 'filled';
  },
}));
vi.mock('../kit/imageBlobs', () => ({
  imageUrl: (blob: Blob) => `blob:${blob.size}`,
  releaseImage: (url: string) => released.push(url),
}));

let TAB = '';
let bridge: PlayedBridge;

const chat = () => useChatStore.getState().chats[TAB];
const waiting = () => chat()?.waiting ?? [];
/** The words entered in the terminal's box, in order. */
const entered = () => fills.asked.map((fill) => fill.text.trim());
const enters = () => terminal.typed.filter((typed) => typed === '\r').length;
/** Waits until Enter has been pressed `count` times in all. */
const pressed = (count: number) =>
  vi.waitFor(() => expect(enters()).toBe(count), { timeout: 5000 });

function image(id: string): PendingImage {
  return { id, ext: 'png', preview: `blob:${id}`, file: new Blob([id], { type: 'image/png' }) };
}

function entry(id: string, text: string, images: readonly PendingImage[] = []): QueuedPrompt {
  return { id, text, images, state: 'waiting' };
}

function type(text: string, images: readonly PendingImage[] = []) {
  setDraftText(TAB, text);
  addDraftImages(TAB, images);
}

async function openChat() {
  TAB = openChatTab({}, '/work/queue');
  bridge = playBridge(TAB);
  bridge.hello();
  await settled();
}

function startTurn(turn = 't1') {
  bridge.event({ kind: 'turn_start', turn });
}

const said = (text: string) => bridge.event({ kind: 'user', text, origin: 'composer', images: 0 });

async function endTurn(reason = 'end', turn = 't1') {
  bridge.event({ kind: 'turn_end', turn, reason, detail: '' });
  await settled();
  await settled();
}

beforeEach(async () => {
  fills.asked.length = 0;
  fills.answers.length = 0;
  terminal.screen = '';
  terminal.typed.length = 0;
  released.length = 0;
  await openChat();
});

afterEach(async () => {
  vi.useRealTimers();
  for (const id of Object.keys(useTerminalStore.getState().tabs)) forgetChat(id);
  useTerminalStore.getState().closeAll();
  useDraftStore.setState({ drafts: {} });
  await settled();
});

describe('nextBatch', () => {
  it('joins the texts in a row into one prompt', () => {
    expect(nextBatch([entry('a', 'one'), entry('b', 'two'), entry('c', 'three')])).toEqual({
      ids: ['a', 'b', 'c'],
      text: 'one\n\ntwo\n\nthree',
      images: [],
    });
  });

  it('stops before a photo entry, and sends a photo entry alone', () => {
    const photo = entry('b', 'look', [image('p')]);
    expect(nextBatch([entry('a', 'one'), photo, entry('c', 'three')])).toMatchObject({
      ids: ['a'],
      text: 'one',
    });
    expect(nextBatch([photo, entry('c', 'three')])).toEqual({
      ids: ['b'],
      text: 'look',
      images: photo.images,
    });
  });

  it('has nothing for an empty list', () => {
    expect(nextBatch([])).toBeNull();
  });
});

describe('sending while busy', () => {
  it('sends at once while idle, as one hand-over that keeps the tab busy until its turn', async () => {
    type('  hello  ');
    expect(await sendDraft(TAB)).toBe('sent');
    expect(fills.asked).toEqual([{ text: 'hello ', mode: 'replace' }]);
    expect(terminal.typed).toEqual(['\r']);
    expect(readDraft(TAB).text).toBe('');
    expect(chat()?.awaitingTurn).toBe(true);
    // The row is the CLI's word on what its box sent.
    expect(chat()?.items).toEqual([]);
    said('hello');
    expect(chat()?.items).toMatchObject([{ kind: 'user', text: 'hello' }]);
    expect(chat()?.items[0]).not.toHaveProperty('fromQueue');
    startTurn();
    expect(chat()?.awaitingTurn).toBe(false);
  });

  it('keeps the draft when the terminal’s box will not take it, and frees the tab', async () => {
    fills.answers.push('draft');
    type('hello');
    expect(await sendDraft(TAB)).toBe('kept');
    expect(readDraft(TAB).text).toBe('hello');
    expect(terminal.typed).toEqual([]);
    expect(chat()?.items.at(-1)).toMatchObject({
      kind: 'notice',
      code: 'submit_blocked',
      detail: 'draft',
    });
    expect(chat()?.awaitingTurn).toBe(false);
  });

  it('queues the draft while a turn runs, and hands it over when the turn ends', async () => {
    startTurn();
    type('first');
    expect(await sendDraft(TAB)).toBe('queued');
    type('second');
    expect(await sendDraft(TAB)).toBe('queued');
    expect(readDraft(TAB).text).toBe('');
    expect(waiting().map((item) => item.text)).toEqual(['first', 'second']);
    expect(entered()).toEqual([]);
    await endTurn();
    await pressed(1);
    expect(entered()).toEqual(['first\n\nsecond']);
    expect(waiting()).toEqual([]);
    expect(chat()).toMatchObject({ awaitingTurn: true, isQueuedHandover: true });
  });

  it('gives the row the CLI reports for a handed-over batch the waiting look, and no other', async () => {
    startTurn();
    type('first');
    await sendDraft(TAB);
    type('second');
    await sendDraft(TAB);
    await endTurn();
    await pressed(1);
    said('first\n\nsecond');
    startTurn('t2');
    await endTurn('end', 't2');
    type('typed now');
    await sendDraft(TAB);
    said('typed now');
    const rows = chat()?.items.filter((item) => item.kind === 'user');
    expect(rows).toMatchObject([
      { text: 'first\n\nsecond', fromQueue: true },
      { text: 'typed now' },
    ]);
    expect(rows?.[1]).not.toHaveProperty('fromQueue');
  });

  it('hands the list over however the turn ends', async () => {
    let count = 0;
    for (const reason of ['end', 'aborted', 'error']) {
      startTurn(reason);
      type(reason);
      await sendDraft(TAB);
      await endTurn(reason, reason);
      count += 1;
      await pressed(count);
      expect(entered().at(-1)).toBe(reason);
      startTurn(`${reason}-next`);
      await endTurn('end', `${reason}-next`);
    }
  });

  it('queues while a hand-over waits for its turn, too', async () => {
    type('one');
    await sendDraft(TAB);
    type('two');
    expect(await sendDraft(TAB)).toBe('queued');
    expect(entered()).toEqual(['one']);
  });

  it('never holds a slash command', async () => {
    startTurn();
    type('/compact');
    expect(await sendDraft(TAB)).toBe('sent');
    expect(waiting()).toEqual([]);
    expect(terminal.typed).toContain('\u001b[200~/compact\u001b[201~');
  });

  it('keeps the draft when the list is full', async () => {
    startTurn();
    for (let index = 0; index < MAX_WAITING; index += 1) {
      type(`m${index}`);
      expect(await sendDraft(TAB)).toBe('queued');
    }
    type('one too many');
    expect(await sendDraft(TAB)).toBe('full');
    expect(readDraft(TAB).text).toBe('one too many');
    expect(waiting()).toHaveLength(MAX_WAITING);
  });

  it('says so when there is nothing to send', async () => {
    type('   ');
    expect(await sendDraft(TAB)).toBe('empty');
    expect(entered()).toEqual([]);
  });

  it('send now queues the draft first, then stops the turn; its end hands everything over', async () => {
    startTurn();
    type('waiting');
    await sendDraft(TAB);
    type('and this');
    expect(await sendDraft(TAB, { now: true })).toBe('queued');
    expect(bridge.sent('abort')).toHaveLength(1);
    expect(waiting().map((item) => item.text)).toEqual(['waiting', 'and this']);
    await endTurn('aborted');
    await pressed(1);
    expect(entered()).toEqual(['waiting\n\nand this']);
  });

  it('send now with an empty box still stops the turn for what waits', async () => {
    startTurn();
    type('waiting');
    await sendDraft(TAB);
    expect(await sendDraft(TAB, { now: true })).toBe('empty');
    expect(bridge.sent('abort')).toHaveLength(1);
  });

  it('counts a hand-over that starts no turn in 20 s as ended, and sends what waits', async () => {
    vi.useFakeTimers();
    type('one');
    const first = sendDraft(TAB);
    await vi.advanceTimersByTimeAsync(200);
    expect(await first).toBe('sent');
    type('two');
    await sendDraft(TAB);
    expect(chat()?.awaitingTurn).toBe(true);
    await vi.advanceTimersByTimeAsync(19_000);
    expect(entered()).toEqual(['one']);
    await vi.advanceTimersByTimeAsync(1500);
    await vi.dynamicImportSettled();
    await vi.advanceTimersByTimeAsync(200);
    expect(entered()).toEqual(['one', 'two']);
    expect(enters()).toBe(2);
    expect(chat()).toMatchObject({ awaitingTurn: true, isQueuedHandover: true });
  });

  it('forgets that a batch came from the list once its hand-over times out', async () => {
    vi.useFakeTimers();
    startTurn();
    type('queued');
    await sendDraft(TAB);
    bridge.event({ kind: 'turn_end', turn: 't1', reason: 'end', detail: '' });
    await vi.dynamicImportSettled();
    await vi.advanceTimersByTimeAsync(200);
    expect(chat()?.isQueuedHandover).toBe(true);
    await vi.advanceTimersByTimeAsync(20_500);
    expect(chat()).toMatchObject({ awaitingTurn: false, isQueuedHandover: false });
    said('typed in the terminal');
    expect(chat()?.items.findLast((item) => item.kind === 'user')).not.toHaveProperty('fromQueue');
  });

  it('a hand-over that reaches no turn leaves the tab free', async () => {
    type('one');
    await sendDraft(TAB);
    bridge.event({ kind: 'notice', code: 'submit_failed', detail: 'held' });
    expect(chat()?.awaitingTurn).toBe(false);
  });
});

describe('photos in the list', () => {
  function answerImages() {
    const answered = new Set<string>();
    return window.setInterval(() => {
      for (const command of bridge.sent('image')) {
        const id = String(command.id);
        if (answered.has(id)) continue;
        answered.add(id);
        bridge.say({ type: 'image_saved', id, path: `/cache/${id}.png` });
      }
    }, 5);
  }

  it('types a photo entry into the terminal alone, after the texts ahead of it', async () => {
    terminal.screen = '❯ [Image #1]';
    const answering = answerImages();
    try {
      startTurn();
      type('text first');
      await sendDraft(TAB);
      type('see this', [image('p')]);
      await sendDraft(TAB);
      await endTurn();
      await pressed(1);
      expect(entered()).toEqual(['text first']);
      startTurn('t2');
      await endTurn('end', 't2');
      await pressed(2);
      expect(fills.asked).toEqual([
        { text: 'text first ', mode: 'replace' },
        { text: ' see this ', mode: 'append' },
      ]);
      expect(terminal.typed.some((typed) => typed.includes('see this'))).toBe(false);
      expect(waiting()).toEqual([]);
    } finally {
      window.clearInterval(answering);
    }
  });

  it('keeps a photo entry that could not be attached first, failed, and stops there', async () => {
    startTurn();
    type('see this', [image('p')]);
    await sendDraft(TAB);
    type('after it');
    await sendDraft(TAB);
    await endTurn();
    // The bridge could not save the image.
    const [command] = bridge.sent('image');
    bridge.say({ type: 'image_failed', id: command?.id, reason: 'disk' });
    await vi.waitFor(() => expect(waiting()[0]?.state).toBe('failed'), { timeout: 5000 });
    expect(waiting().map((item) => item.text)).toEqual(['see this', 'after it']);
    expect(chat()?.awaitingTurn).toBe(false);
    await deliverWaiting(TAB);
    expect(bridge.sent('image')).toHaveLength(1);
    expect(entered()).toEqual([]);
    // Sending again tries the photo again.
    sendNow(TAB);
    await vi.waitFor(() => expect(bridge.sent('image')).toHaveLength(2), { timeout: 5000 });
  });
});

describe('mentions in the list', () => {
  it('types a joined batch that mentions a file into the terminal whole, through the fill', async () => {
    startTurn();
    type('first');
    await sendDraft(TAB);
    type('then read @src/auth.rs');
    await sendDraft(TAB);
    await endTurn();
    await pressed(1);
    expect(fills.asked).toEqual([{ text: 'first\n\nthen read @src/auth.rs ', mode: 'replace' }]);
    // Typed prompts are the plugin's to report.
    expect(chat()?.items.filter((item) => item.kind === 'user')).toEqual([]);
    expect(waiting()).toEqual([]);
    expect(chat()?.awaitingTurn).toBe(true);
  });

  it('keeps a batch the terminal’s box would not take first, failed, and stops there', async () => {
    startTurn();
    type('see @README.md');
    await sendDraft(TAB);
    type('and this');
    await sendDraft(TAB);
    fills.answers.push('dialog');
    await endTurn();
    await vi.waitFor(() => expect(waiting()[0]?.state).toBe('failed'), { timeout: 5000 });
    expect(waiting().map((item) => [item.text, item.state])).toEqual([
      ['see @README.md', 'failed'],
      ['and this', 'waiting'],
    ]);
    expect(terminal.typed).toEqual([]);
    expect(chat()?.awaitingTurn).toBe(false);
    expect(chat()?.items.at(-1)).toMatchObject({
      kind: 'notice',
      code: 'submit_blocked',
      detail: 'dialog',
    });
  });
});

describe('taking back', () => {
  beforeEach(() => startTurn());

  it('moves one entry into the box, its text ahead of what is typed and its photos after', async () => {
    type('mine', [image('a')]);
    await sendDraft(TAB);
    type('typed', [image('b')]);
    const [first] = waiting();
    expect(takeBack(TAB, first?.id ?? '')).toBe(true);
    expect(readDraft(TAB).text).toBe('mine\ntyped');
    expect(readDraft(TAB).images.map((item) => item.id)).toEqual(['b', 'a']);
    expect(waiting()).toEqual([]);
  });

  it('deletes one entry without sending it or touching the box, and lets its photos go', async () => {
    type('drop me', [image('a')]);
    await sendDraft(TAB);
    type('keep me');
    await sendDraft(TAB);
    type('typed');
    discard(TAB, waiting()[0]?.id ?? '');
    expect(waiting().map((entry) => entry.text)).toEqual(['keep me']);
    expect(readDraft(TAB).text).toBe('typed');
    expect(released).toEqual(['blob:a']);
  });

  it('moves nothing when the photos would not fit', async () => {
    type('photos', ['a', 'b', 'c'].map(image));
    await sendDraft(TAB);
    type('typed', ['d', 'e', 'f'].map(image));
    expect(takeBack(TAB, waiting()[0]?.id ?? '')).toBe(false);
    expect(waiting()).toHaveLength(1);
    expect(readDraft(TAB).text).toBe('typed');
    expect(released).toEqual([]);
  });

  it('takes the whole list back in order, stopping before photos that no longer fit', async () => {
    type('one', ['a', 'b'].map(image));
    await sendDraft(TAB);
    type('two');
    await sendDraft(TAB);
    type('three', ['c', 'd', 'e', 'f'].map(image));
    await sendDraft(TAB);
    type('four');
    await sendDraft(TAB);
    expect(takeBackAll(TAB)).toBe(2);
    expect(readDraft(TAB).text).toBe('one\ntwo');
    expect(readDraft(TAB).images).toHaveLength(2);
    expect(waiting().map((item) => item.text)).toEqual(['three', 'four']);
  });
});

describe('when the tab can no longer wait', () => {
  it('gives the list back to the box when the chat falls back to the terminal', async () => {
    startTurn();
    type('one', [image('a')]);
    await sendDraft(TAB);
    type('two');
    await sendDraft(TAB);
    type('draft');
    bridge.end();
    expect(chat()?.phase).toBe('unavailable');
    expect(waiting()).toEqual([]);
    expect(readDraft(TAB).text).toBe('one\n\ntwo\n\ndraft');
    expect(readDraft(TAB).images.map((item) => item.id)).toEqual(['a']);
    expect(chat()?.awaitingTurn).toBe(false);
  });

  it('drops the list and the draft with the tab, releasing every preview', async () => {
    startTurn();
    type('one', [image('a')]);
    await sendDraft(TAB);
    type('draft', [image('b')]);
    forgetChat(TAB);
    expect(released.sort()).toEqual(['blob:a', 'blob:b']);
    expect(readDraft(TAB).text).toBe('');
  });

  it('keeps the draft across a fresh start of the same tab', async () => {
    type('kept');
    bridge.end();
    bridge = playBridge(TAB);
    expect(chat()?.phase).toBe('waiting');
    expect(readDraft(TAB).text).toBe('kept');
  });
});
