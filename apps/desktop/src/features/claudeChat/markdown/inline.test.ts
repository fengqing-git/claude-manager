import { describe, expect, it } from 'vitest';
import { type Inline, parseInline } from './inline';

const text = (value: string): Inline => ({ kind: 'text', text: value });
const code = (value: string): Inline => ({ kind: 'code', text: value });

describe('code spans', () => {
  it('reads the command from the message that showed stray backticks', () => {
    const line =
      '在这里的输入框里输入下面这条命令，token 只会显示在你的终端里： ``` ! grep DASHBOARD_TOKEN ~/.config/example/dashboard.env ```';
    expect(parseInline(line)).toEqual([
      text('在这里的输入框里输入下面这条命令，token 只会显示在你的终端里： '),
      code('! grep DASHBOARD_TOKEN ~/.config/example/dashboard.env'),
    ]);
  });

  it('closes on a run of the same length only', () => {
    expect(parseInline('`` ! grep TOKEN ``')).toEqual([code('! grep TOKEN')]);
    expect(parseInline('``foo`bar``')).toEqual([code('foo`bar')]);
    expect(parseInline('` foo `` bar `')).toEqual([code('foo `` bar')]);
    expect(parseInline('`foo``bar``')).toEqual([text('`foo'), code('bar')]);
  });

  it('takes one padding space off each side, and only when both sides have one', () => {
    expect(parseInline('`` `cm shell` ``')).toEqual([code('`cm shell`')]);
    expect(parseInline('` `` `')).toEqual([code('``')]);
    expect(parseInline('`  ``  `')).toEqual([code(' `` ')]);
    expect(parseInline('` a`')).toEqual([code(' a')]);
    expect(parseInline('` `')).toEqual([code(' ')]);
    expect(parseInline('`  `')).toEqual([code('  ')]);
  });

  it('reads line breaks inside a span as spaces', () => {
    expect(parseInline('``\nfoo\nbar  \nbaz\n``')).toEqual([code('foo bar   baz')]);
  });

  it('keeps an opening run without a closer as the backticks it is', () => {
    expect(parseInline('```foo``')).toEqual([text('```foo``')]);
    expect(parseInline('a ` b')).toEqual([text('a ` b')]);
  });

  it('keeps backslashes inside a span as written', () => {
    expect(parseInline('`foo\\`bar`')).toEqual([code('foo\\'), text('bar`')]);
  });

  it('wins over emphasis and links that start before it', () => {
    expect(parseInline('*foo`*`')).toEqual([text('*foo'), code('*')]);
    expect(parseInline('[not a `link](/foo`)')).toEqual([
      text('[not a '),
      code('link](/foo'),
      text(')'),
    ]);
    expect(parseInline('`<a href="`">`')).toEqual([code('<a href="'), text('">`')]);
  });

  it('does not open after an escaped backtick', () => {
    expect(parseInline('\\`not code\\`')).toEqual([text('`not code`')]);
    expect(parseInline('\\``code`')).toEqual([text('`'), code('code')]);
  });
});

describe('emphasis and links', () => {
  it('reads code inside bold', () => {
    expect(parseInline('**use `cm shell` here**')).toEqual([
      { kind: 'strong', children: [text('use '), code('cm shell'), text(' here')] },
    ]);
  });

  it('nests italic and bold', () => {
    expect(parseInline('***both***')).toEqual([
      { kind: 'strong', children: [{ kind: 'em', children: [text('both')] }] },
    ]);
    expect(parseInline('*a **b** c*')).toEqual([
      {
        kind: 'em',
        children: [text('a '), { kind: 'strong', children: [text('b')] }, text(' c')],
      },
    ]);
  });

  it('leaves stars with spaces around them alone', () => {
    expect(parseInline('2 * 3 * 4')).toEqual([text('2 * 3 * 4')]);
    expect(parseInline('**not\nacross lines**')).toEqual([text('**not\nacross lines**')]);
  });

  it('strikes through', () => {
    expect(parseInline('~~gone~~ ~/.config')).toEqual([
      { kind: 'strike', children: [text('gone')] },
      text(' ~/.config'),
    ]);
  });

  it('keeps escaped markup as text', () => {
    expect(parseInline('\\*not em\\* and \\[x\\](y)')).toEqual([text('*not em* and [x](y)')]);
  });

  it('reads a link with markup in its text and brackets in its address', () => {
    expect(parseInline('[the **guide**](https://en.wikipedia.org/wiki/Foo_(bar) "Foo")')).toEqual([
      {
        kind: 'link',
        destination: 'https://en.wikipedia.org/wiki/Foo_(bar)',
        children: [text('the '), { kind: 'strong', children: [text('guide')] }],
      },
    ]);
  });

  it('finds bare addresses before markup can cut through them', () => {
    expect(parseInline('**http://192.0.2.10**。')).toEqual([
      { kind: 'strong', children: [{ kind: 'url', url: 'http://192.0.2.10' }] },
      text('。'),
    ]);
    expect(parseInline('see https://x.example/a*b*c now')).toEqual([
      text('see '),
      { kind: 'url', url: 'https://x.example/a*b*c' },
      text(' now'),
    ]);
  });
});

describe('addresses in running text', () => {
  it('links an address whose link text is the address itself', () => {
    const url = 'https://github.com/a/b/pull/12';
    expect(parseInline(`[${url}](${url})`)).toEqual([
      { kind: 'link', destination: url, children: [{ kind: 'url', url }] },
    ]);
  });

  it('ends an address at full-width punctuation and at bold marks', () => {
    expect(parseInline('打开 **http://192.0.2.10**，输入密码')).toEqual([
      text('打开 '),
      { kind: 'strong', children: [{ kind: 'url', url: 'http://192.0.2.10' }] },
      text('，输入密码'),
    ]);
    expect(parseInline('[文档](https://x.example/a)，**务必**先备份')).toEqual([
      { kind: 'link', destination: 'https://x.example/a', children: [text('文档')] },
      text('，'),
      { kind: 'strong', children: [text('务必')] },
      text('先备份'),
    ]);
  });

  it('ends an address at the Chinese or Japanese written right after it', () => {
    expect(parseInline('打开http://localhost:3000/login就能看到')).toEqual([
      text('打开'),
      { kind: 'url', url: 'http://localhost:3000/login' },
      text('就能看到'),
    ]);
    expect(parseInline('http://localhost:3000を開く')).toEqual([
      { kind: 'url', url: 'http://localhost:3000' },
      text('を開く'),
    ]);
    const encoded = 'https://x.example/wiki/%E4%B8%AD%E6%96%87?q=a#b';
    expect(parseInline(`${encoded} 这里`)).toEqual([{ kind: 'url', url: encoded }, text(' 这里')]);
    expect(parseInline('http://localhost:3000/就能看到')).toEqual([
      { kind: 'url', url: 'http://localhost:3000/' },
      text('就能看到'),
    ]);
  });

  it('keeps the Chinese that names a page or is asked for in an address', () => {
    for (const url of ['https://x.example/wiki/中文', 'https://x.example/s?q=中文&page=2']) {
      expect(parseInline(`见 ${url}，第二节`)).toEqual([
        text('见 '),
        { kind: 'url', url },
        text('，第二节'),
      ]);
    }
  });

  it('keeps every backslash of a Windows path', () => {
    expect(parseInline('C:\\Users\\me\\.claude\\settings.json and \\\\server\\share')).toEqual([
      text('C:\\Users\\me\\.claude\\settings.json and \\\\server\\share'),
    ]);
  });
});

describe('line breaks in a table’s cell', () => {
  it('starts a new line at each way of writing one, but not inside code', () => {
    const line: Inline = { kind: 'break' };
    expect(parseInline('a<br>b<br/>c<BR />d `<br>`', true)).toEqual([
      text('a'),
      line,
      text('b'),
      line,
      text('c'),
      line,
      text('d '),
      code('<br>'),
    ]);
  });

  it('stays text everywhere else', () => {
    expect(parseInline('a<br>b')).toEqual([text('a<br>b')]);
  });
});

describe('long input', () => {
  const quick = (input: string) => {
    const started = performance.now();
    parseInline(input);
    return performance.now() - started;
  };

  it('stays linear on delimiters that never close', () => {
    expect(quick('**a '.repeat(50_000))).toBeLessThan(500);
    expect(quick('*a '.repeat(50_000))).toBeLessThan(500);
    expect(quick('[a '.repeat(50_000))).toBeLessThan(500);
    expect(quick('~~a '.repeat(50_000))).toBeLessThan(500);
    expect(quick('**a\n'.repeat(50_000))).toBeLessThan(500);
    expect(quick('**a** '.repeat(50_000))).toBeLessThan(500);
    expect(quick(`https://x.example/${'_'.repeat(40_000)}a`)).toBeLessThan(500);
  });

  it('stays fast on backtick runs of every length', () => {
    const runs = Array.from({ length: 400 }, (_, index) => `${'`'.repeat(index + 1)}x`).join(' ');
    expect(quick(runs)).toBeLessThan(500);
    expect(quick('` '.repeat(100_000))).toBeLessThan(500);
  });
});
