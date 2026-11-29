import type { On, ToolCallResult } from 'claude-code';
import { expect, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

const PATH = '/home/dev/app/src/main.rs';
const BASH = {
  stdout: '\u001b[32mok\u001b[0m 3 passed\n',
  stderr: 'warning: slow test\n',
  interrupted: false,
  returnCodeInterpretation: 'No matches found',
};
const HUNK = {
  oldStart: 40,
  oldLines: 3,
  newStart: 40,
  newLines: 3,
  lines: [' a', '-b', '+c', ' d'],
};
const EDIT = {
  filePath: PATH,
  oldString: 'b',
  newString: 'c',
  originalFile: 'a\nb\nd\n',
  structuredPatch: [HUNK],
  userModified: false,
  replaceAll: false,
};
const PNG =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAwS2OUAAAAABJRU5ErkJggg==';
const IMAGE = { type: 'image', file: { base64: PNG, type: 'image/png', originalSize: 51234 } };

/** `$.tool.call` by a name known only at run time. */
type CallAny = (input: Record<string, unknown>) => Promise<unknown>;

/** The tool beneath answers each call with what it was told last. */
function toolBeneath(on: On) {
  let answer: ToolCallResult = { result: {} };
  on('tool.call', () => answer);
  return (next: ToolCallResult) => {
    answer = next;
  };
}

/** A main-loop call whose tool answers `record`. */
function ran(tool: string, record: unknown) {
  return { tool, record };
}

/** The `detail` of every `tool_end` sent, in order; null for an event without one. */
async function detailsSent(view: ReturnType<typeof bridge>) {
  return (await view.sent('tool_end')).map((event) => event.detail ?? null);
}

/** A hunk of `count` lines, each `line`. */
function hunk(count: number, line = '+x', at = 1) {
  return {
    oldStart: at,
    oldLines: 0,
    newStart: at,
    newLines: count,
    lines: Array(count).fill(line),
  };
}

test('each kind of detail is built from the tool’s own record', async ($, on) => {
  const view = bridge(on);
  const answer = toolBeneath(on);
  const calls = [
    ran('Bash', BASH),
    ran('Edit', EDIT),
    ran('Write', {
      type: 'create',
      filePath: `${PATH}.new`,
      content: 'x\n',
      structuredPatch: [],
      originalFile: null,
    }),
    ran('WebSearch', {
      query: 'tauri webview',
      results: [
        'Here is what I found.',
        {
          tool_use_id: 's1',
          content: [
            { title: 'Tauri', url: 'https://tauri.app/' },
            { title: 'Docs', url: 'http://example.com/docs', snippet: 'Not on the wire.' },
          ],
        },
      ],
      durationSeconds: 1.2,
    }),
    ran('WebFetch', {
      bytes: 18234,
      code: 200,
      codeText: 'OK',
      result: 'A summary.',
      durationMs: 40,
      url: 'https://tauri.app/',
    }),
    ran('Read', IMAGE),
    ran('Read', {
      type: 'text',
      file: { filePath: PATH, content: 'a', numLines: 1, startLine: 1, totalLines: 1 },
    }),
    ran('Grep', { mode: 'content', numFiles: 1, filenames: [PATH], content: `${PATH}:1:a` }),
  ];

  await view.open($);
  for (const { tool, record } of calls) {
    answer({ result: record, text: 'what the model read' });
    await ($.tool.call as unknown as CallAny)({ tool, input: 'any' });
  }

  expect(await detailsSent(view)).toEqual([
    {
      kind: 'bash',
      stdout: BASH.stdout,
      stderr: BASH.stderr,
      interrupted: false,
      note: 'No matches found',
      cut: 0,
    },
    { kind: 'patch', path: PATH, created: false, cut: 0, hunks: [HUNK] },
    { kind: 'patch', path: `${PATH}.new`, created: true, cut: 0, hunks: [] },
    {
      kind: 'sources',
      query: 'tauri webview',
      sources: [
        { title: 'Tauri', url: 'https://tauri.app/' },
        { title: 'Docs', url: 'http://example.com/docs' },
      ],
    },
    { kind: 'fetch', url: 'https://tauri.app/', code: 200, bytes: 18234 },
    { kind: 'image', mediaType: 'image/png', data: PNG, bytes: 51234 },
    null,
    null,
  ]);
  const [ended] = await view.sent('tool_end');
  expect(ended?.text).toBe('what the model read');
  await view.close();
});

test('a command’s output is cut to the wire’s bounds and the cut is counted', async ($, on) => {
  const view = bridge(on);
  const answer = toolBeneath(on);

  await view.open($);
  answer({
    result: {
      stdout: 'o'.repeat(70_000),
      stderr: 'e'.repeat(20_000),
      interrupted: true,
      returnCodeInterpretation: 'n'.repeat(400),
    },
  });
  await $.tool.call({ tool: 'Bash', command: 'yes' });

  expect(await detailsSent(view)).toEqual([
    {
      kind: 'bash',
      stdout: 'o'.repeat(65_536),
      stderr: 'e'.repeat(16_384),
      interrupted: true,
      note: 'n'.repeat(300),
      cut: 70_000 - 65_536,
    },
  ]);
  await view.close();
});

test('a patch keeps 40 hunks, 2000 lines and 200 000 characters, in order, and counts the lines left', async ($, on) => {
  const view = bridge(on);
  const answer = toolBeneath(on);
  const patches = [
    // Forty-five hunks of one line.
    Array.from({ length: 45 }, (_, index) => hunk(1, '+x', index * 10 + 1)),
    // Three hunks of 900 lines: the third is cut, its numbers kept as the CLI gave them.
    [hunk(900, '+a', 1), hunk(900, '+b', 1000), hunk(900, '+c', 2000)],
    // One long line, cut to 1000 characters.
    [hunk(1, `+${'l'.repeat(1499)}`)],
    // 250 lines of 1000 characters: 200 of them fit.
    [hunk(250, `+${'w'.repeat(999)}`)],
  ];

  await view.open($);
  for (const structuredPatch of patches) {
    answer({ result: { ...EDIT, structuredPatch } });
    await $.tool.call({ tool: 'Edit', file_path: PATH, old_string: 'b', new_string: 'c' });
  }
  const [hunks, lines, long, wide] = (await detailsSent(view)) as {
    hunks: { lines: string[]; newStart: number; newLines: number }[];
    cut: number;
  }[];

  expect(hunks?.hunks).toHaveLength(40);
  expect(hunks?.cut).toBe(5);
  expect(lines?.hunks.map((item) => item.lines.length)).toEqual([900, 900, 200]);
  expect(lines?.hunks[2]).toMatchObject({ newStart: 2000, newLines: 900 });
  expect(lines?.cut).toBe(700);
  expect(long?.hunks[0]?.lines[0]).toBe(`+${'l'.repeat(999)}`);
  expect(long?.cut).toBe(0);
  expect(wide?.hunks[0]?.lines).toHaveLength(200);
  expect(wide?.cut).toBe(50);
  await view.close();
});

test('sources are cut to twenty, titles to 300 characters, and only web addresses are kept', async ($, on) => {
  const view = bridge(on);
  const answer = toolBeneath(on);
  const kept = Array.from({ length: 24 }, (_, index) => ({
    title: index === 0 ? 't'.repeat(400) : `Hit ${index}`,
    url: `https://example.com/${index}`,
  }));
  const refused = [
    { title: 'Script', url: 'javascript:alert(1)' },
    { title: 'File', url: 'file:///etc/passwd' },
    { title: 'Shouting', url: 'HTTPS://example.com/' },
    { title: 'Long', url: `https://example.com/${'a'.repeat(2048)}` },
    { title: 'Bell', url: 'https://example.com/\u0007' },
  ];

  await view.open($);
  answer({
    result: {
      query: 'q'.repeat(400),
      results: [{ tool_use_id: 's1', content: [...refused, ...kept] }],
      durationSeconds: 2,
    },
  });
  // Typed loosely: this build's WebSearch input and the published types differ on `mode`.
  await ($.tool.call as unknown as CallAny)({ tool: 'WebSearch', query: 'q' });
  for (const url of ['file:///etc/passwd', `https://example.com/${'a'.repeat(2048)}`]) {
    answer({ result: { bytes: 1, code: 200, codeText: 'OK', result: '', durationMs: 1, url } });
    await $.tool.call({ tool: 'WebFetch', url, prompt: 'Read it.' });
  }
  answer({ result: { bytes: null, code: 404, codeText: 'Not Found', url: 'https://a.b/' } });
  await $.tool.call({ tool: 'WebFetch', url: 'https://a.b/', prompt: 'Read it.' });
  const [search, ...fetches] = (await detailsSent(view)) as {
    query: string;
    sources: { title: string; url: string }[];
  }[];

  expect(search?.query).toBe('q'.repeat(300));
  expect(search?.sources).toHaveLength(20);
  expect(search?.sources[0]).toEqual({ title: 't'.repeat(300), url: 'https://example.com/0' });
  expect(search?.sources.at(-1)?.url).toBe('https://example.com/19');
  expect(fetches).toEqual([
    null,
    null,
    { kind: 'fetch', url: 'https://a.b/', code: 404, bytes: null },
  ]);
  await view.close();
});

test('an image over 524 288 characters of base64 is told without its data', async ($, on) => {
  const view = bridge(on);
  const answer = toolBeneath(on);

  await view.open($);
  for (const base64 of ['A'.repeat(524_288), 'A'.repeat(524_289)]) {
    answer({ result: { type: 'image', file: { base64, type: 'image/webp', originalSize: 9 } } });
    await $.tool.call({ tool: 'Read', file_path: '/home/dev/a.webp' });
  }
  const [fits, over] = (await detailsSent(view)) as { data: string | null; bytes: number }[];

  expect(fits?.data).toHaveLength(524_288);
  expect(over).toEqual({ kind: 'image', mediaType: 'image/webp', data: null, bytes: 9 });
  await view.close();
});

test('a record of another shape gives no detail', async ($, on) => {
  const view = bridge(on);
  const answer = toolBeneath(on);
  const malformed = [
    ran('Bash', null),
    ran('Bash', 'ok'),
    ran('Bash', [BASH]),
    ran('Bash', { ...BASH, stdout: 5 }),
    ran('Bash', { stdout: '', stderr: '' }),
    ran('Bash', { ...BASH, returnCodeInterpretation: null }),
    ran('Bash', { ...BASH, isImage: true }),
    ran('Bash', { ...BASH, backgroundTaskId: 'b1' }),
    ran('Edit', { ...EDIT, filePath: 'src/main.rs' }),
    ran('Edit', { ...EDIT, filePath: '/home/dev/../etc/passwd' }),
    ran('Edit', { ...EDIT, structuredPatch: 'diff' }),
    ran('Edit', { ...EDIT, structuredPatch: [{ ...HUNK, oldStart: -1 }] }),
    ran('Edit', { ...EDIT, structuredPatch: [{ ...HUNK, newLines: 1.5 }] }),
    ran('Edit', { ...EDIT, structuredPatch: [HUNK, { ...HUNK, lines: [' a', 2] }] }),
    ran('Edit', { ...EDIT, staged: true }),
    ran('Write', { type: 'replace', filePath: PATH, structuredPatch: [] }),
    ran('WebSearch', { query: 'q', results: 'none' }),
    ran('WebSearch', { query: 'q', results: [{ content: [{ title: 1, url: 'https://a.b/' }] }] }),
    ran('WebSearch', { query: 'q', results: [{ tool_use_id: 's1' }] }),
    ran('WebFetch', { bytes: 1, code: '200', url: 'https://a.b/' }),
    ran('WebFetch', { bytes: -1, code: 200, url: 'https://a.b/' }),
    ran('Read', { ...IMAGE, file: { ...IMAGE.file, type: 'image/svg+xml' } }),
    ran('Read', { ...IMAGE, file: { ...IMAGE.file, base64: '<svg onload=alert(1)>' } }),
    ran('Read', { ...IMAGE, file: { ...IMAGE.file, base64: '' } }),
    ran('Read', { ...IMAGE, file: { ...IMAGE.file, originalSize: '51234' } }),
    ran('Read', { type: 'pdf', file: { filePath: PATH, base64: PNG, originalSize: 1 } }),
  ];

  await view.open($);
  for (const { tool, record } of malformed) {
    answer({ result: record, text: 'what the model read' });
    await ($.tool.call as unknown as CallAny)({ tool, input: 'any' });
  }

  expect(await detailsSent(view)).toEqual(malformed.map(() => null));
  await view.close();
});

test('an errored, refused or subagent call carries no detail', async ($, on) => {
  const view = bridge(on);
  const answer = toolBeneath(on);

  await view.open($);
  answer({ isError: true, result: BASH, text: 'Exit code 1' });
  await $.tool.call({ tool: 'Bash', command: 'false' });
  answer({ deny: 'Refused beneath.' });
  await $.tool.call({ tool: 'Bash', command: 'make deploy' });
  answer({ result: BASH, text: 'ok' });
  await $.tool.call({ tool: 'Bash', command: 'ls', agentId: 'a1' });
  await $.tool.call({ tool: 'Bash', command: 'ls' });
  const ended = await view.sent('tool_end');

  expect(ended.map((event) => event.isError)).toEqual([true, true, false, false]);
  expect(ended.map((event) => 'detail' in event)).toEqual([false, false, false, true]);
  expect(ended[2]?.agent).toBe('a1');
  await view.close();
});

test('an event that would pass 900 000 characters goes without its detail', async ($, on) => {
  const view = bridge(on);
  const answer = toolBeneath(on);
  // Each control character takes six in JSON: 200 000 of them pass the bound five times over.
  const heavy = [hunk(200, `+${'\u0001'.repeat(999)}`)];

  await view.open($);
  answer({ result: { ...EDIT, structuredPatch: heavy }, text: 'The file was updated.' });
  await $.tool.call({ tool: 'Edit', file_path: PATH, old_string: 'b', new_string: 'c' });
  answer({ result: EDIT, text: 'The file was updated.' });
  await $.tool.call({ tool: 'Edit', file_path: PATH, old_string: 'b', new_string: 'c' });
  const ended = await view.sent('tool_end');

  expect(ended.map((event) => 'detail' in event)).toEqual([false, true]);
  expect(ended[0]?.text).toBe('The file was updated.');
  expect(ended.every((event) => JSON.stringify(event).length <= 900_000)).toBe(true);
  await view.close();
});
