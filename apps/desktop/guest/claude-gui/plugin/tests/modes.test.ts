import type { ConfigRow, On } from 'claude-code';
import { type Engine, expect, type Plugin, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

const DOCUMENTED = ['default', 'Proactive', 'Concise', 'Explanatory', 'Learning'];
const OFFERED = [...DOCUMENTED, 'Diagrams first'];
const PRESENTATION = { isFullscreen: false, columns: 80 };
const TYPED = { kind: 'composer' as const };

/** An organization's plugin, seated above, that refuses this plugin's reads once the session started. */
const REFUSING: Plugin = {
  name: 'org',
  tier: 'prepend',
  register(on) {
    let isStarted = false;
    on('session.start', async (_$, e, next) => {
      const started = await next(e);
      isStarted = true;
      return started;
    });
    on('settings.read', (_$, e, next) =>
      isStarted && next.origin.plugin === 'cm' ? { deny: 'Not for this plugin.' } : next(e),
    );
    on('config.list', (_$, e, next) =>
      isStarted && next.origin.plugin === 'cm' ? { deny: 'Not for this plugin.' } : next(e),
    );
  },
};

/** The `/config` row that chooses the output style, as the menu would draw it. */
function styleRow(over: Partial<ConfigRow> = {}): ConfigRow {
  return {
    key: 'outputStyle',
    label: 'Output style',
    kind: 'choice',
    value: 'default',
    options: OFFERED,
    provider: { plugin: 'engine', tier: 'core' },
    isLocked: false,
    ...over,
  };
}

const THEME: ConfigRow = {
  key: 'theme',
  label: 'Theme',
  kind: 'choice',
  value: 'dark',
  options: ['dark', 'light'],
  provider: { plugin: 'engine', tier: 'core' },
  isLocked: false,
};

/** The menu beneath: its rows as they stand when asked. */
function menu(on: On, rows: () => ConfigRow[]) {
  on('config.list', () => ({ value: rows() }));
}

/** The CLI's commands beneath: each run it got, answered by `answer`. */
function commands(on: On, answer: (command: string, args: string) => string) {
  const runs: { command: string; args: string }[] = [];
  on('command.run', (_, e) => {
    runs.push({ command: e.command, args: e.args });
    return { text: answer(e.command, e.args) };
  });
  return runs;
}

/** A prompt the CLI composes in the style named; null for the default one. */
function compose($: Engine, name: string | null) {
  return $.prompt.compose({
    model: 'claude-opus-5-5',
    promptModel: 'claude-opus-5-5',
    surfaces: [],
    tools: [],
    outputStyle: name === null ? null : { name, isKeepingCodingInstructions: false },
    traits: [],
  });
}

test('the modes come from the /config row that chooses the style', async ($, on) => {
  const view = bridge(on);
  menu(on, () => [THEME, styleRow({ value: 'Concise' })]);

  await view.open($);
  await view.command({ type: 'read_modes' });

  expect(await view.sent('modes')).toEqual([
    {
      kind: 'modes',
      fast: false,
      outputStyle: 'Concise',
      outputStyles: OFFERED,
      isStyleListComplete: true,
      isStyleLocked: false,
    },
  ]);
  await view.close();
});

test('a row is found by its label too, and a locked one says so', async ($, on) => {
  const view = bridge(on);
  menu(on, () => [styleRow({ key: 'style', label: 'Output Style', isLocked: true })]);

  await view.open($);
  await view.command({ type: 'read_modes' });

  expect(await view.sent('modes')).toEqual([
    expect.objectContaining({
      outputStyle: null,
      outputStyles: OFFERED,
      isStyleListComplete: true,
      isStyleLocked: true,
    }),
  ]);
  await view.close();
});

test('without a row the documented styles are offered, and the setting names the one in force', async ($, on) => {
  const view = bridge(on, { settings: { outputStyle: 'Explanatory' } });
  let rows = [THEME];
  menu(on, () => rows);

  await view.open($);
  await view.command({ type: 'read_modes' });
  // A row that offers no choices still names the style in force, and its lock.
  rows = [THEME, styleRow({ kind: 'text', options: undefined, value: 'Learning', isLocked: true })];
  await view.command({ type: 'read_modes' });

  expect(await view.sent('modes')).toEqual([
    {
      kind: 'modes',
      fast: false,
      outputStyle: 'Explanatory',
      outputStyles: DOCUMENTED,
      isStyleListComplete: false,
      isStyleLocked: false,
    },
    {
      kind: 'modes',
      fast: false,
      outputStyle: 'Learning',
      outputStyles: DOCUMENTED,
      isStyleListComplete: false,
      isStyleLocked: true,
    },
  ]);
  await view.close();
});

test('names the wire would not take are left out, and the list is then not whole', async ($, on) => {
  const view = bridge(on);
  const odd = ['Concise', '', 'x'.repeat(101), 'Bad\nname', 7 as unknown as string];
  menu(on, () => [styleRow({ options: odd, value: 'Default' })]);

  await view.open($);
  await view.command({ type: 'read_modes' });

  expect(await view.sent('modes')).toEqual([
    expect.objectContaining({
      outputStyle: null,
      outputStyles: ['Concise'],
      isStyleListComplete: false,
    }),
  ]);
  await view.close();
});

test(
  'with every call refused the modes say what is known',
  { plugins: [REFUSING] },
  async ($, on) => {
    const view = bridge(on);

    await view.open($);
    await view.command({ type: 'read_modes' });

    expect(await view.sent('modes')).toEqual([
      {
        kind: 'modes',
        fast: null,
        outputStyle: null,
        outputStyles: DOCUMENTED,
        isStyleListComplete: false,
        isStyleLocked: false,
      },
    ]);
    await view.close();
  },
);

test('fast mode reads as on from the settings, unless it is opted into per session', async ($, on) => {
  const settings: Record<string, unknown> = { fastMode: true };
  const view = bridge(on, { settings });
  menu(on, () => [styleRow()]);

  await view.open($);
  await view.command({ type: 'read_modes' });
  settings.fastModePerSessionOptIn = true;
  await view.command({ type: 'read_modes' });

  expect((await view.sent('modes')).map((modes) => modes.fast)).toEqual([true, false]);
  await view.close();
});

test('the style a prompt was composed in is the one in force, told once it changes', async ($, on) => {
  const view = bridge(on);
  menu(on, () => [styleRow({ value: 'default' })]);
  on('prompt.compose', () => ({ sections: [] }));

  await view.open($);
  await view.command({ type: 'read_modes' });
  await compose($, 'Learning');
  await compose($, 'Learning');
  await view.command({ type: 'read_modes' });
  await compose($, null);

  expect((await view.sent('modes')).map((modes) => modes.outputStyle)).toEqual([
    null,
    'Learning',
    'Learning',
    null,
  ]);
  await view.close();
});

test('a style of the list is switched to with /output-style, and the view hears what is in force', async ($, on) => {
  const view = bridge(on);
  let style = 'Explanatory';
  menu(on, () => [styleRow({ value: style })]);
  on('prompt.compose', () => ({ sections: [] }));
  const runs = commands(on, (_, args) => {
    style = args;
    return `Set output style to ${args}`;
  });

  await view.open($);
  await view.command({ type: 'read_modes' });
  // A prompt composed before the switch names the style it was in.
  await compose($, 'Explanatory');
  await view.command({ type: 'set_output_style', requestId: 'm-2', name: 'concise' });

  expect(runs).toEqual([{ command: 'output-style', args: 'Concise' }]);
  expect(await view.sent('output_style')).toEqual([
    {
      kind: 'output_style',
      requestId: 'm-2',
      name: 'concise',
      current: 'Concise',
      text: 'Set output style to Concise',
    },
  ]);
  expect((await view.sent('modes')).at(-1)?.outputStyle).toBe('Concise');
  expect(await view.sent('command_output')).toEqual([]);
  await view.close();
});

test('a name outside the list is refused without running a command', async ($, on) => {
  const view = bridge(on);
  menu(on, () => [styleRow({ value: 'Concise' })]);
  const runs = commands(on, () => '');

  await view.open($);
  await view.command({ type: 'read_modes' });
  await view.command({ type: 'set_output_style', requestId: 'm-2', name: 'Pirate' });

  expect(runs).toEqual([]);
  const [refused] = await view.sent('output_style');
  expect(refused).toMatchObject({
    kind: 'output_style',
    requestId: 'm-2',
    name: 'Pirate',
    current: 'Concise',
  });
  expect(String(refused?.text)).toContain('Pirate');
  await view.close();
});

test('fast mode is switched with /fast, and the view hears the CLI’s word and the setting', async ($, on) => {
  const settings: Record<string, unknown> = {};
  const view = bridge(on, { settings });
  menu(on, () => [styleRow()]);
  const runs = commands(on, (_, args) => {
    if (args === 'on') settings.fastMode = true;
    else delete settings.fastMode;
    return args === 'on' ? 'Fast mode ON' : 'Fast mode OFF';
  });

  await view.open($);
  await view.command({ type: 'set_fast', requestId: 'm-1', isOn: true });
  await view.command({ type: 'read_modes' });
  await view.command({ type: 'set_fast', requestId: 'm-3', isOn: false });
  await view.command({ type: 'read_modes' });

  expect(runs).toEqual([
    { command: 'fast', args: 'on' },
    { command: 'fast', args: 'off' },
  ]);
  expect(await view.sent('fast')).toEqual([
    { kind: 'fast', requestId: 'm-1', isOn: true, text: 'Fast mode ON', setting: true },
    { kind: 'fast', requestId: 'm-3', isOn: false, text: 'Fast mode OFF', setting: false },
  ]);
  expect((await view.sent('modes')).map((modes) => modes.fast)).toEqual([true, false]);
  expect(await view.sent('command_output')).toEqual([]);
  await view.close();
});

test('a refused /fast is passed on as the CLI said it, and confirms nothing', async ($, on) => {
  const view = bridge(on, { settings: {} });
  menu(on, () => [styleRow()]);
  commands(on, () => 'Fast mode requires usage credits');

  await view.open($);
  await view.command({ type: 'set_fast', requestId: 'm-1', isOn: true });
  await view.command({ type: 'read_modes' });

  expect(await view.sent('fast')).toEqual([
    {
      kind: 'fast',
      requestId: 'm-1',
      isOn: true,
      text: 'Fast mode requires usage credits',
      setting: false,
    },
  ]);
  expect((await view.sent('modes'))[0]?.fast).toBe(false);
  await view.close();
});

test('a /fast typed in the terminal is told to the view, with what its words asked', async ($, on) => {
  const settings: Record<string, unknown> = { fastMode: true };
  const view = bridge(on, { settings });
  commands(on, (_, args) => {
    if (args === 'off') delete settings.fastMode;
    return args === 'off' ? 'Fast mode OFF' : '';
  });

  await view.open($);
  await $.command.run({ command: 'fast', args: 'off', origin: TYPED, presentation: PRESENTATION });
  await $.command.run({ command: 'fast', args: '', origin: TYPED, presentation: PRESENTATION });

  expect(await view.sent('fast')).toEqual([
    { kind: 'fast', requestId: null, isOn: false, text: 'Fast mode OFF', setting: false },
    { kind: 'fast', requestId: null, isOn: null, text: '', setting: false },
  ]);
  expect((await view.sent('command_output')).map((output) => output.name)).toEqual([
    'fast',
    'fast',
  ]);
  await view.close();
});

test('an /output-style or a /config run elsewhere tells the view the modes again', async ($, on) => {
  const view = bridge(on);
  let style = 'default';
  menu(on, () => [styleRow({ value: style })]);
  on('prompt.compose', () => ({ sections: [] }));
  commands(on, (command, args) => {
    if (command === 'output-style') style = args;
    return '';
  });

  await view.open($);
  await view.command({ type: 'read_modes' });
  await compose($, null);
  await $.command.run({
    command: 'output-style',
    args: 'Learning',
    origin: TYPED,
    presentation: PRESENTATION,
  });
  style = 'Concise';
  await $.command.run({ command: 'config', args: '', origin: TYPED, presentation: PRESENTATION });
  await $.command.run({
    command: 'effort',
    args: 'high',
    origin: TYPED,
    presentation: PRESENTATION,
  });

  expect((await view.sent('modes')).map((modes) => modes.outputStyle)).toEqual([
    null,
    'Learning',
    'Concise',
  ]);
  expect((await view.sent('command_output')).map((output) => output.name)).toEqual([
    'output-style',
    'config',
    'effort',
  ]);
  await view.close();
});

test('a mode command without its request or with the wrong kind of value is not acted on', async ($, on) => {
  const view = bridge(on);
  menu(on, () => [styleRow()]);
  const runs = commands(on, () => '');

  await view.open($);
  await view.command({ type: 'set_fast', requestId: 'm-1', isOn: 'yes' });
  await view.command({ type: 'set_fast', isOn: true });
  await view.command({ type: 'set_output_style', requestId: 'm-2', name: 3 });

  expect(runs).toEqual([]);
  expect(await view.sent('fast', 'output_style')).toEqual([]);
  await view.close();
});
