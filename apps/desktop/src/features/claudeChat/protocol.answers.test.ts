import { describe, expect, it } from 'vitest';
import { type ChatEvent, parseBridgeLine } from './protocol';

const line = (value: unknown) => JSON.stringify(value);
const eventOf = (raw: object): ChatEvent | null => {
  const message = parseBridgeLine(line({ type: 'event', event: raw }));
  return message?.type === 'event' ? message.event : null;
};

describe('the file list the bridge answers', () => {
  it('keeps sound entries, best first as sent, and whether it was cut', () => {
    expect(
      parseBridgeLine(
        line({
          type: 'files',
          requestId: 'f-1',
          entries: [
            { path: 'src/auth.rs', isDir: false },
            { path: 'src/auth/', isDir: true },
          ],
          isPartial: true,
        }),
      ),
    ).toEqual({
      type: 'files',
      requestId: 'f-1',
      entries: [
        { path: 'src/auth.rs', isDir: false },
        { path: 'src/auth/', isDir: true },
      ],
      isPartial: true,
    });
  });

  it('drops every entry that is not a plain relative path of its kind', () => {
    const bad = [
      { path: '/etc/passwd', isDir: false },
      { path: '../outside', isDir: false },
      { path: 'src/../../outside', isDir: false },
      { path: 'src/./a.rs', isDir: false },
      { path: 'src//a.rs', isDir: false },
      { path: 'a\nb', isDir: false },
      { path: 'a\u0007b', isDir: false },
      { path: '', isDir: false },
      { path: 'x'.repeat(1025), isDir: false },
      { path: 'src', isDir: true },
      { path: 'src/', isDir: false },
      { path: 'src/', isDir: 'yes' },
      { path: 12, isDir: false },
      'src/a.rs',
      null,
    ];
    const message = parseBridgeLine(
      line({ type: 'files', requestId: 'f-2', entries: [...bad, { path: 'ok.md', isDir: false }] }),
    );
    expect(message).toEqual({
      type: 'files',
      requestId: 'f-2',
      entries: [{ path: 'ok.md', isDir: false }],
      isPartial: false,
    });
  });

  it('takes at most 50 entries and a path of at most 1024 characters', () => {
    const entries = Array.from({ length: 60 }, (_, index) => ({ path: `f${index}`, isDir: false }));
    const message = parseBridgeLine(line({ type: 'files', requestId: 'f-3', entries }));
    expect(message?.type === 'files' && message.entries).toHaveLength(50);
    const longest = parseBridgeLine(
      line({
        type: 'files',
        requestId: 'f-4',
        entries: [{ path: 'x'.repeat(1024), isDir: false }],
      }),
    );
    expect(longest?.type === 'files' && longest.entries).toHaveLength(1);
  });

  it('refuses an answer without a sound request id or a list', () => {
    for (const raw of [
      { type: 'files', requestId: 'F-1', entries: [] },
      { type: 'files', requestId: 'f_1', entries: [] },
      { type: 'files', requestId: 'f'.repeat(41), entries: [] },
      { type: 'files', requestId: 'f-1' },
      { type: 'files', requestId: 'f-1', entries: {} },
      { type: 'files_failed' },
      { type: 'files_failed', requestId: 7 },
    ]) {
      expect(parseBridgeLine(line(raw)), JSON.stringify(raw)).toBeNull();
    }
    expect(parseBridgeLine(line({ type: 'files_failed', requestId: 'f-1' }))).toEqual({
      type: 'files_failed',
      requestId: 'f-1',
    });
  });
});

describe('the notes folder the bridge answers with', () => {
  const PATH = '/home/luke/.local/share/claude-manager/session-notes/root-session';

  it('is read when it is a plain absolute path', () => {
    expect(parseBridgeLine(line({ type: 'notes_folder', requestId: 'n-1', path: PATH }))).toEqual({
      type: 'notes_folder',
      requestId: 'n-1',
      path: PATH,
    });
  });

  it('is a failure, at once, when its path is one the app would not name to Claude', () => {
    for (const path of ['/home/my name/notes', '/home/luke/../root', 'notes', '', 7, null]) {
      expect(
        parseBridgeLine(line({ type: 'notes_folder', requestId: 'n-2', path })),
        JSON.stringify(path),
      ).toEqual({ type: 'notes_failed', requestId: 'n-2' });
    }
  });

  it('is nothing without a sound request id, which nobody could be waiting on', () => {
    expect(
      parseBridgeLine(line({ type: 'notes_folder', requestId: 'N 1', path: PATH })),
    ).toBeNull();
    expect(parseBridgeLine(line({ type: 'notes_failed' }))).toBeNull();
  });
});

describe('the plugin’s answers to the view', () => {
  it('reads a fill, filled or refused for one of its four reasons', () => {
    expect(
      eventOf({ kind: 'prompt_filled', requestId: 'p-1', isFilled: true, refusal: null }),
    ).toEqual({ kind: 'prompt_filled', requestId: 'p-1', isFilled: true, refusal: null });
    for (const refusal of ['dialog', 'no_composer', 'draft', 'unknown']) {
      expect(
        eventOf({ kind: 'prompt_filled', requestId: 'p-1', isFilled: false, refusal }),
      ).toMatchObject({ refusal });
    }
    for (const raw of [
      { kind: 'prompt_filled', requestId: 'p-1', isFilled: false, refusal: 'busy' },
      { kind: 'prompt_filled', requestId: 'p-1', isFilled: false },
      { kind: 'prompt_filled', requestId: 'p-1', isFilled: 'false', refusal: null },
      { kind: 'prompt_filled', isFilled: true, refusal: null },
    ]) {
      expect(eventOf(raw), JSON.stringify(raw)).toBeNull();
    }
  });

  it('reads a stop, its words cut to 300 characters', () => {
    expect(
      eventOf({
        kind: 'task_stop',
        requestId: 's-1',
        task: 'bash_7',
        ok: false,
        text: 'x'.repeat(400),
      }),
    ).toEqual({
      kind: 'task_stop',
      requestId: 's-1',
      task: 'bash_7',
      ok: false,
      text: 'x'.repeat(300),
    });
    for (const raw of [
      { kind: 'task_stop', requestId: 's-1', task: 'bash_7' },
      { kind: 'task_stop', requestId: 's-1', task: '', ok: true },
      { kind: 'task_stop', requestId: 's-1', task: 'a\nb', ok: true },
      { kind: 'task_stop', requestId: 's-1', task: 'x'.repeat(257), ok: true },
      { kind: 'task_stop', requestId: null, task: 'bash_7', ok: true },
    ]) {
      expect(eventOf(raw), JSON.stringify(raw)).toBeNull();
    }
  });

  it('reads `/fast`, asked for or typed, and what the setting is afterwards', () => {
    expect(
      eventOf({ kind: 'fast', requestId: 'm-1', isOn: true, text: 'Fast mode ON', setting: true }),
    ).toEqual({ kind: 'fast', requestId: 'm-1', isOn: true, text: 'Fast mode ON', setting: true });
    expect(eventOf({ kind: 'fast', requestId: null, isOn: null, text: '', setting: null })).toEqual(
      {
        kind: 'fast',
        requestId: null,
        isOn: null,
        text: '',
        setting: null,
      },
    );
    expect(
      eventOf({
        kind: 'fast',
        requestId: null,
        isOn: false,
        text: 'y'.repeat(600),
        setting: false,
      }),
    ).toMatchObject({ text: 'y'.repeat(500) });
    for (const raw of [
      { kind: 'fast', isOn: true, text: '', setting: true },
      { kind: 'fast', requestId: 'M-1', isOn: true, text: '', setting: true },
      { kind: 'fast', requestId: null, isOn: 'on', text: '', setting: true },
      { kind: 'fast', requestId: null, isOn: true, text: '', setting: 1 },
    ]) {
      expect(eventOf(raw), JSON.stringify(raw)).toBeNull();
    }
  });

  it('reads the effort the CLI set, as `/effort` left it, `auto` included', () => {
    expect(
      eventOf({ kind: 'effort', requestId: 'm-5', level: 'max', text: 'Set effort level to max' }),
    ).toEqual({ kind: 'effort', requestId: 'm-5', level: 'max', text: 'Set effort level to max' });
    expect(eventOf({ kind: 'effort', requestId: null, level: 'auto' })).toEqual({
      kind: 'effort',
      requestId: null,
      level: 'auto',
      text: '',
    });
    expect(
      eventOf({ kind: 'effort', requestId: 'm-5', level: null, text: 'Unknown option' }),
    ).toEqual({ kind: 'effort', requestId: 'm-5', level: null, text: 'Unknown option' });
    // One a newer CLI has.
    expect(eventOf({ kind: 'effort', requestId: 'm-5', level: 'ultra', text: '' })).toEqual({
      kind: 'effort',
      requestId: 'm-5',
      level: 'ultra',
      text: '',
    });
    for (const raw of [
      { kind: 'effort', level: 'high', text: '' },
      { kind: 'effort', requestId: 'M-5', level: 'high', text: '' },
      { kind: 'effort', requestId: null, level: 'very high', text: '' },
      { kind: 'effort', requestId: null, level: 'High', text: '' },
      { kind: 'effort', requestId: null, level: 3, text: '' },
    ]) {
      expect(eventOf(raw), JSON.stringify(raw)).toBeNull();
    }
  });

  it('reads that a model switch let the prompt cache go, and nothing else for it', () => {
    expect(
      eventOf({
        kind: 'model',
        requestId: 'm-4',
        model: 'claude-sonnet-5-5',
        text: '',
        isCacheWarm: true,
        contextTokens: 21_825,
      }),
    ).toEqual({
      kind: 'model',
      requestId: 'm-4',
      model: 'claude-sonnet-5-5',
      text: '',
      isCacheWarm: true,
    });
    expect(
      eventOf({ kind: 'model', requestId: null, model: 'claude-sonnet-5-5', isCacheWarm: 'yes' }),
    ).not.toHaveProperty('isCacheWarm');
  });

  it('reads the session’s model, as `/model` left it or as it moved elsewhere', () => {
    expect(
      eventOf({ kind: 'model', requestId: 'm-3', model: 'claude-sonnet-5-5', text: 'Set model' }),
    ).toEqual({ kind: 'model', requestId: 'm-3', model: 'claude-sonnet-5-5', text: 'Set model' });
    expect(eventOf({ kind: 'model', requestId: null, model: 'claude-haiku-5-5' })).toEqual({
      kind: 'model',
      requestId: null,
      model: 'claude-haiku-5-5',
      text: '',
    });
    expect(
      eventOf({ kind: 'model', requestId: 'm-3', model: null, text: 'z'.repeat(600) }),
    ).toEqual({ kind: 'model', requestId: 'm-3', model: null, text: 'z'.repeat(500) });
    for (const raw of [
      { kind: 'model', model: 'claude-sonnet-5-5', text: '' },
      { kind: 'model', requestId: 'M-3', model: 'claude-sonnet-5-5', text: '' },
      { kind: 'model', requestId: null, model: '', text: '' },
      { kind: 'model', requestId: null, model: 'x'.repeat(257), text: '' },
      { kind: 'model', requestId: null, model: 5, text: '' },
    ]) {
      expect(eventOf(raw), JSON.stringify(raw)).toBeNull();
    }
  });

  it('reads `/output-style`, the default as null', () => {
    expect(
      eventOf({
        kind: 'output_style',
        requestId: 'm-2',
        name: 'Concise',
        current: 'Concise',
        text: '',
      }),
    ).toEqual({
      kind: 'output_style',
      requestId: 'm-2',
      name: 'Concise',
      current: 'Concise',
      text: '',
    });
    expect(
      eventOf({
        kind: 'output_style',
        requestId: 'm-2',
        name: 'default',
        current: null,
        text: 'ok',
      }),
    ).toMatchObject({ current: null });
    for (const raw of [
      { kind: 'output_style', requestId: 'm-2', name: '', current: null },
      { kind: 'output_style', requestId: 'm-2', name: 'x'.repeat(101), current: null },
      { kind: 'output_style', requestId: 'm-2', name: 'a\tb', current: null },
      { kind: 'output_style', requestId: 'm-2', name: 'Concise', current: 'a\u0000' },
      { kind: 'output_style', requestId: 'm-2', name: 'Concise', current: 3 },
      { kind: 'output_style', name: 'Concise', current: null },
    ]) {
      expect(eventOf(raw), JSON.stringify(raw)).toBeNull();
    }
  });

  it('reads the modes, keeping at most 60 sound style names', () => {
    const names = ['default', 'Concise', '', 'x'.repeat(101), 'a\nb', 7];
    expect(
      eventOf({
        kind: 'modes',
        fast: false,
        outputStyle: null,
        outputStyles: names,
        isStyleListComplete: true,
        isStyleLocked: false,
      }),
    ).toEqual({
      kind: 'modes',
      fast: false,
      outputStyle: null,
      outputStyles: ['default', 'Concise'],
      isStyleListComplete: true,
      isStyleLocked: false,
    });
    const many = Array.from({ length: 80 }, (_, index) => `Style ${index}`);
    const modes = eventOf({
      kind: 'modes',
      fast: null,
      outputStyle: 'Style 1',
      outputStyles: many,
    });
    expect(modes).toMatchObject({ fast: null, isStyleListComplete: false, isStyleLocked: false });
    expect(modes?.kind === 'modes' && modes.outputStyles).toHaveLength(60);
    for (const raw of [
      { kind: 'modes', fast: 'no', outputStyle: null, outputStyles: [] },
      { kind: 'modes', fast: null, outputStyle: '', outputStyles: [] },
      { kind: 'modes', fast: null, outputStyle: null },
    ]) {
      expect(eventOf(raw), JSON.stringify(raw)).toBeNull();
    }
  });
});

describe('the numbers of a turn’s end', () => {
  const end = { kind: 'turn_end', turn: 't1', reason: 'answer', detail: '' };

  it('keeps duration, usage and cost when the CLI gave them', () => {
    expect(
      eventOf({
        ...end,
        durationMs: 72000,
        usage: { input: 1200, output: 8400, cacheRead: 51000, cacheWrite: 3100 },
        costUsd: 0.42,
      }),
    ).toEqual({
      ...end,
      durationMs: 72000,
      usage: { input: 1200, output: 8400, cacheRead: 51000, cacheWrite: 3100 },
      costUsd: 0.42,
    });
    expect(eventOf(end)).toEqual(end);
  });

  it('leaves out a number out of bounds and still ends the turn', () => {
    const usage = { input: 1, output: 2, cacheRead: 3, cacheWrite: 4 };
    for (const extra of [
      { durationMs: -1 },
      { durationMs: 1.5 },
      { durationMs: '100' },
      { usage: { ...usage, output: -2 } },
      { usage: { ...usage, cacheWrite: undefined } },
      { usage: [1, 2, 3, 4] },
      { costUsd: -0.01 },
      { costUsd: 'free' },
    ]) {
      expect(eventOf({ ...end, ...extra }), JSON.stringify(extra)).toEqual(end);
    }
    expect(eventOf({ ...end, costUsd: 0 })).toEqual({ ...end, costUsd: 0 });
  });
});

describe('a bridge message inside an event', () => {
  it('is no event at all', () => {
    expect(
      parseBridgeLine(
        line({ type: 'event', event: { kind: 'files', requestId: 'f-1', entries: [] } }),
      ),
    ).toBeNull();
  });
});
