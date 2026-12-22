import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { Markdown } from './Markdown';
import { parseBlocks } from './markdown/blocks';

describe('parseBlocks', () => {
  it('reads the blocks models write', () => {
    const kinds = parseBlocks(
      [
        '# Title',
        '',
        'Some text',
        'on two lines',
        '',
        '- a',
        '- b',
        '',
        '```rust',
        'fn main() {}',
        '```',
        '',
        '> quoted',
        '',
        '| A | B |',
        '|---|---|',
        '| 1 | 2 |',
      ].join('\n'),
    ).map((block) => block.kind);
    expect(kinds).toEqual(['heading', 'paragraph', 'list', 'code', 'quote', 'table']);
  });

  it('runs an unfinished fence to the end while it streams', () => {
    expect(parseBlocks('```\nline one\nline two')).toEqual([
      { kind: 'code', language: '', text: 'line one\nline two' },
    ]);
  });
});

describe('Markdown', () => {
  it('never turns text from Linux into markup', () => {
    const { container } = render(
      <Markdown text={'<img src=x onerror=alert(1)> **<script>x</script>**'} onLink={() => {}} />,
    );
    expect(container.querySelector('img')).toBeNull();
    expect(container.querySelector('script')).toBeNull();
    expect(container.textContent).toContain('<img src=x onerror=alert(1)>');
  });

  it('links only http and https, through the handler', () => {
    const onLink = vi.fn();
    render(
      <Markdown text={'[safe](https://a.example/x) [bad](javascript:alert(1))'} onLink={onLink} />,
    );
    const link = screen.getByRole('link', { name: 'safe' });
    link.click();
    expect(onLink).toHaveBeenCalledWith('https://a.example/x');
    expect(screen.queryByRole('link', { name: 'bad' })).toBeNull();
  });

  it('links a bare address, leaving the sentence its punctuation', () => {
    const onLink = vi.fn();
    const { container } = render(
      <Markdown
        text={'Open https://localhost:5173/app. Or `https://a.example/b`'}
        onLink={onLink}
      />,
    );
    screen.getByRole('link', { name: 'https://localhost:5173/app' }).click();
    expect(onLink).toHaveBeenCalledWith('https://localhost:5173/app');
    expect(container.textContent).toContain('/app. Or');
    screen.getByRole('link', { name: 'https://a.example/b' }).click();
    expect(onLink).toHaveBeenLastCalledWith('https://a.example/b');
  });

  it('opens the files it names: in code, in running text and as a link target', () => {
    const onPath = vi.fn();
    render(
      <Markdown
        text={
          'See `README.md`, docs/setup.md and src/auth.rs:42. Also [the guide](docs/guide.md#L7).'
        }
        onLink={() => {}}
        onPath={onPath}
      />,
    );
    const open = (name: string) => screen.getByRole('button', { name }).click();
    open('README.md');
    expect(onPath).toHaveBeenLastCalledWith({ path: 'README.md' });
    open('docs/setup.md');
    expect(onPath).toHaveBeenLastCalledWith({ path: 'docs/setup.md' });
    open('src/auth.rs:42');
    expect(onPath).toHaveBeenLastCalledWith({ path: 'src/auth.rs', line: 42 });
    open('the guide');
    expect(onPath).toHaveBeenLastCalledWith({ path: 'docs/guide.md', line: 7 });
  });

  it('leaves Chinese glued to a path out of it', () => {
    const onPath = vi.fn();
    render(<Markdown text={'见docs/setup.md。'} onLink={() => {}} onPath={onPath} />);
    screen.getByRole('button', { name: 'docs/setup.md' }).click();
    expect(onPath).toHaveBeenCalledWith({ path: 'docs/setup.md' });
  });

  it('reads a long Chinese paragraph quickly when paths can be opened', () => {
    const started = performance.now();
    render(<Markdown text={'中'.repeat(20_000)} onLink={() => {}} onPath={() => {}} />);
    expect(performance.now() - started).toBeLessThan(1000);
  });

  it('keeps paths as text without a handler, and words that only look like paths', () => {
    const { container } = render(
      <Markdown text={'Use and/or TCP/IP, `user.name` and docs/setup.md'} onLink={() => {}} />,
    );
    expect(screen.queryAllByRole('button')).toHaveLength(0);
    expect(container.textContent).toContain('docs/setup.md');
    render(
      <Markdown text={'Use and/or TCP/IP and `user.name`'} onLink={() => {}} onPath={() => {}} />,
    );
    expect(screen.queryAllByRole('button')).toHaveLength(0);
  });

  it('colors code without treating any of it as markup', () => {
    render(
      <Markdown text={'```js\nconst a = "<img src=x onerror=alert(1)>";\n```'} onLink={vi.fn()} />,
    );
    expect(document.querySelector('img')).toBeNull();
    expect(screen.getByText('"<img src=x onerror=alert(1)>"')).toBeInTheDocument();
    expect(screen.getByText('const').tagName).toBe('SPAN');
  });
  it('shows a numbered step’s fenced command as a code block, without stray backticks', () => {
    const onCopy = vi.fn();
    const { container } = render(
      <Markdown
        text={[
          '1. 浏览器打开 **http://192.0.2.10**。',
          '2. 在这里的输入框里输入下面这条命令，token 只会显示在你的终端里：',
          '   ```',
          '   ! grep DASHBOARD_TOKEN ~/.config/example/dashboard.env',
          '   ```',
          '3. 复制等号后面那一长串。',
        ].join('\n')}
        onLink={() => {}}
        onCopy={onCopy}
      />,
    );
    const steps = container.querySelectorAll('ol > li');
    expect(steps).toHaveLength(3);
    expect(steps[1]?.querySelector('pre')?.textContent).toBe(
      '! grep DASHBOARD_TOKEN ~/.config/example/dashboard.env',
    );
    expect(container.textContent).not.toContain('`');
    screen.getByRole('button', { name: 'common.copy' }).click();
    expect(onCopy).toHaveBeenCalledWith('! grep DASHBOARD_TOKEN ~/.config/example/dashboard.env');
  });

  it('reads code spans of any backtick length as code', () => {
    const { container } = render(
      <Markdown text={'Run `` ! grep TOKEN ~/.env `` or ``` echo `date` ```.'} onLink={() => {}} />,
    );
    const spans = [...container.querySelectorAll('code')].map((node) => node.textContent);
    expect(spans).toEqual(['! grep TOKEN ~/.env', 'echo `date`']);
    expect(container.textContent).toBe('Run ! grep TOKEN ~/.env or echo `date`.');
  });

  it('lets long code break after a path separator, copying as written', () => {
    const path = '~/Library/Application Support/dev.zoe.claude-manager/conversations/x.jsonl';
    const { container } = render(<Markdown text={`See \`${path}\``} onLink={() => {}} />);
    const node = container.querySelector('code');
    expect(node?.querySelectorAll('wbr')).toHaveLength(5);
    expect(node?.textContent).toBe(path);
  });

  it('numbers a list from where it starts and keeps counting across blank lines', () => {
    const { container } = render(<Markdown text={'3. c\n\n4. d'} onLink={() => {}} />);
    const list = container.querySelector('ol');
    expect(list?.getAttribute('start')).toBe('3');
    expect(list?.children).toHaveLength(2);
  });

  it('draws a list’s tasks as boxes that say how each one stands', () => {
    const { container } = render(
      <Markdown text={'- [x] write it\n- [ ] ship it\n- a note'} onLink={() => {}} />,
    );
    const items = [...container.querySelectorAll('li')];
    expect(items.map((item) => item.textContent)).toEqual(['write it', 'ship it', 'a note']);
    const marks = screen.getAllByRole('img');
    expect(marks.map((mark) => mark.getAttribute('aria-label'))).toEqual([
      'chat.markdown.taskDone',
      'chat.markdown.taskOpen',
    ]);
    expect(marks.map((mark) => mark.closest('li'))).toEqual(items.slice(0, 2));
  });

  it('breaks lines inside a table’s cells and keeps its columns to their sides', () => {
    const { container } = render(
      <Markdown text={'| A | B |\n|---|:---:|\n| 1 | x<br>y |'} onLink={() => {}} />,
    );
    const cell = container.querySelectorAll('td')[1];
    expect(cell?.querySelectorAll('br')).toHaveLength(1);
    expect(cell?.textContent).toBe('xy');
    expect(cell).toHaveAttribute('data-align', 'center');
    expect(container.querySelectorAll('[data-align]')).toHaveLength(2);
  });
});
