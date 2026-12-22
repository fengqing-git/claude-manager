import { describe, expect, it } from 'vitest';
import { type Block, parseBlocks } from './blocks';

const paragraph = (text: string): Block => ({ kind: 'paragraph', text });
const code = (text: string, language = ''): Block => ({ kind: 'code', language, text });

/** The reply whose second step showed its command as stray backticks around a chip. */
const LOGIN_STEPS = [
  '**登录：**',
  '',
  '1. 浏览器打开 **http://192.0.2.10**。',
  '2. 在这里的输入框里输入下面这条命令，token 只会显示在你的终端里：',
  '   ```',
  '   ! grep DASHBOARD_TOKEN ~/.config/example/dashboard.env',
  '   ```',
  '3. 复制等号后面那一长串，粘贴到登录页的 token 框里。token 有效期到 2030-01-01。',
  '',
  '**能看什么：**',
].join('\n');

describe('fences', () => {
  it('reads a fence inside a numbered step as that step’s code', () => {
    expect(parseBlocks(LOGIN_STEPS)).toEqual([
      paragraph('**登录：**'),
      {
        kind: 'list',
        ordered: true,
        start: 1,
        items: [
          [paragraph('浏览器打开 **http://192.0.2.10**。')],
          [
            paragraph('在这里的输入框里输入下面这条命令，token 只会显示在你的终端里：'),
            code('! grep DASHBOARD_TOKEN ~/.config/example/dashboard.env'),
          ],
          [
            paragraph(
              '复制等号后面那一长串，粘贴到登录页的 token 框里。token 有效期到 2030-01-01。',
            ),
          ],
        ],
      },
      paragraph('**能看什么：**'),
    ]);
  });

  it('closes only on a fence of the same kind and at least the same length', () => {
    expect(parseBlocks('~~~\n```\ninner\n```\n~~~')).toEqual([code('```\ninner\n```')]);
    expect(parseBlocks('````md\n```js\nx\n```\n````')).toEqual([code('```js\nx\n```', 'md')]);
  });

  it('takes a fence’s own indentation off its lines', () => {
    expect(parseBlocks('  ```bash\n  ls -la\n    nested\n  ```')).toEqual([
      code('ls -la\n  nested', 'bash'),
    ]);
  });

  it('reads backticks with backticks after them on one line as inline code, not a fence', () => {
    expect(parseBlocks('``` ! grep TOKEN ```\nnext')).toEqual([
      paragraph('``` ! grep TOKEN ```\nnext'),
    ]);
  });

  it('runs an unfinished fence to the end while it streams, in a step too', () => {
    expect(parseBlocks('```\nline one\nline two')).toEqual([code('line one\nline two')]);
    expect(parseBlocks('1. run:\n   ```sh\n   cargo te')).toEqual([
      {
        kind: 'list',
        ordered: true,
        start: 1,
        items: [[paragraph('run:'), code('cargo te', 'sh')]],
      },
    ]);
  });

  it('keeps blank lines inside a step’s fence', () => {
    const [list] = parseBlocks('- step\n  ```\n  a\n\n  b\n  ```\n- next');
    expect(list).toMatchObject({
      kind: 'list',
      items: [[paragraph('step'), code('a\n\nb')], [paragraph('next')]],
    });
  });

  it('reads a fence inside a quote', () => {
    expect(parseBlocks('> ```\n> x\n> ```')).toEqual([{ kind: 'quote', blocks: [code('x')] }]);
  });
});

describe('lists', () => {
  it('keeps counting across blank lines between steps', () => {
    expect(parseBlocks('1. a\n\n2. b\n\n3. c')).toEqual([
      {
        kind: 'list',
        ordered: true,
        start: 1,
        items: [[paragraph('a')], [paragraph('b')], [paragraph('c')]],
      },
    ]);
  });

  it('starts where the first number says', () => {
    expect(parseBlocks('3. c\n4. d')).toMatchObject([{ kind: 'list', start: 3 }]);
  });

  it('nests a list under a step, indented as models write it', () => {
    const nested = {
      kind: 'list',
      ordered: false,
      start: 1,
      items: [[paragraph('x')], [paragraph('y')]],
    };
    const expected = [
      {
        kind: 'list',
        ordered: true,
        start: 1,
        items: [[paragraph('a'), nested], [paragraph('b')]],
      },
    ];
    expect(parseBlocks('1. a\n   - x\n   - y\n2. b')).toEqual(expected);
    expect(parseBlocks('1. a\n  - x\n  - y\n2. b')).toEqual(expected);
  });

  it('starts a new list when the kind of marker changes', () => {
    expect(parseBlocks('1. a\n- b').map((block) => block.kind)).toEqual(['list', 'list']);
  });

  it('ends a list at an unindented line', () => {
    expect(parseBlocks('- a\nafter').map((block) => block.kind)).toEqual(['list', 'paragraph']);
  });

  it('reads a number two columns in as the next step, not a nested one', () => {
    expect(parseBlocks('1. a\n  2. b\n3. c')).toMatchObject([
      { kind: 'list', items: [[paragraph('a')], [paragraph('b')], [paragraph('c')]] },
    ]);
  });

  it('lets only a first number break into a paragraph', () => {
    expect(parseBlocks('Released in\n2024. Big year')).toEqual([
      paragraph('Released in\n2024. Big year'),
    ]);
  });

  it('joins a sloppily indented line to its step', () => {
    expect(parseBlocks('1. first line\n  goes on')).toMatchObject([
      { kind: 'list', items: [[paragraph('first line\ngoes on')]] },
    ]);
  });
});

describe('tasks', () => {
  it('reads the boxes of a list, leaving its plain items plain', () => {
    expect(parseBlocks('- [ ] write it\n- [x] test it\n- ship it')).toEqual([
      {
        kind: 'list',
        ordered: false,
        start: 1,
        items: [[paragraph('write it')], [paragraph('test it')], [paragraph('ship it')]],
        tasks: [false, true, null],
      },
    ]);
    expect(parseBlocks('1. [X] a\n2. [ ] b')).toMatchObject([{ tasks: [true, false] }]);
  });

  it('keeps the box while its words are still to come, and a link that looks like one', () => {
    expect(parseBlocks('- [ ]')).toMatchObject([{ items: [[]], tasks: [false] }]);
    expect(parseBlocks('- [x](https://x.example)')).toEqual([
      {
        kind: 'list',
        ordered: false,
        start: 1,
        items: [[paragraph('[x](https://x.example)')]],
      },
    ]);
  });
});

describe('other blocks', () => {
  it('reads every heading level, clamping the look at the third', () => {
    expect(parseBlocks('# One\n#### Four ##\n#hashtag')).toEqual([
      { kind: 'heading', level: 1, text: 'One' },
      { kind: 'heading', level: 3, text: 'Four' },
      paragraph('#hashtag'),
    ]);
  });

  it('lets a rule end a paragraph', () => {
    expect(parseBlocks('text\n---\nmore')).toEqual([
      paragraph('text'),
      { kind: 'rule' },
      paragraph('more'),
    ]);
  });

  it('keeps an escaped pipe inside its table cell', () => {
    expect(parseBlocks('| Command | Use |\n|---|---|\n| `ps aux \\| grep x` | find |')).toEqual([
      { kind: 'table', head: ['Command', 'Use'], rows: [['`ps aux | grep x`', 'find']] },
    ]);
  });

  it('reads the side each column of a table keeps to', () => {
    expect(parseBlocks('| A | B | C | D |\n|:--|:---:|--:|---|\n| 1 | 2 | 3 | 4 |')).toEqual([
      {
        kind: 'table',
        head: ['A', 'B', 'C', 'D'],
        rows: [['1', '2', '3', '4']],
        aligns: ['left', 'center', 'right', null],
      },
    ]);
  });

  it('reads Windows line endings', () => {
    expect(parseBlocks('```\r\na\r\n```\r\n')).toEqual([code('a')]);
  });

  it('stops nesting deep quotes and lists without failing', () => {
    expect(() => parseBlocks(`${'>'.repeat(200)} deep`)).not.toThrow();
    const ladder = Array.from({ length: 200 }, (_, depth) => `${'  '.repeat(depth)}- level`).join(
      '\n',
    );
    expect(() => parseBlocks(ladder)).not.toThrow();
  });

  it('stays linear on long runs of blank lines and spaces', () => {
    const started = performance.now();
    parseBlocks(`- a\n${'\n'.repeat(40_000)}  b`);
    parseBlocks(`a | b\n${' '.repeat(40_000)}x`);
    expect(performance.now() - started).toBeLessThan(500);
  });

  it('reads a long reply quickly', () => {
    const reply = Array.from(
      { length: 4000 },
      (_, index) => `${index + 1}. step with \`code\`\n   \`\`\`\n   echo ${index}\n   \`\`\`\n`,
    ).join('\n');
    const started = performance.now();
    const [list] = parseBlocks(reply);
    expect(performance.now() - started).toBeLessThan(1000);
    expect(list).toMatchObject({ kind: 'list' });
    expect(list?.kind === 'list' && list.items.length).toBe(4000);
  });
});
