import type { Sink } from './codeRules';
import type { CodeTokenKind } from './codeTokens';

const KEYWORDS = new Set(
  'if then elif else fi for while until do done case esac in function return export local select'.split(
    ' ',
  ),
);
const LEADS_COMMAND = new Set(['if', 'then', 'elif', 'else', 'do', 'while', 'until']);

// `$ `, `% `, Claude Code's `! `, `user@host:~$ `, `(venv) $ ` and `PS C:\> `.
const PROMPT =
  /(?:\([^()\n]{0,40}\)[ \t]*)?(?:[\w.-]+@[\w.-]+(?::\S{0,200}?)?[ \t]?[$#%]|PS [^>\n]{0,200}>|[$%!])[ \t]+/y;
const BLANK = /[ \t\r]+/y;
const COMMENT = /#[^\n]*/y;
const WORD = /[^\s;|&()<>"'`$\\]+/y;
const ASSIGNMENT = /[A-Za-z_]\w*(?=\+?=)/y;
const VARIABLE = /\$(?:\{[^}\n]*\}?|[A-Za-z_]\w*|[0-9@#?$!*-])/y;
const VARIABLES = /\$(?:\{[^}\n]*\}?|[A-Za-z_]\w*|[0-9@#?$!*-])/g;
const ARITHMETIC = /\$\(\([^\n]*?(?:\)\)|(?=\n)|$)/y;
const ANSI_STRING = /\$'(?:[^'\\]|\\[\s\S])*'?/y;
const SINGLE = /'[^']*'?/y;
const QUOTED_TEXT = /[^"\\$`]+/y;
const HEREDOC = /(<<-?)([ \t]*(?:'([^'\n]*)'?|"([^"\n]*)"?|\\?([A-Za-z_][\w-]*)))/y;
const REDIRECT = /\d*(?:<<<|&>>?|>>|>&|<&|<>|>\||[<>])-?\d*/y;
const SEPARATOR = /&&|\|\||;;&?|;&|\|&|[;|&]/y;
const WORD_END = /[\s;|&()<>`]/;
const COMMENT_AFTER = /[\s;|&()]/;

type Role = 'none' | 'command' | 'argument' | 'assignment' | 'name';

interface Frame {
  /** Inside double quotes. */
  readonly quoted: boolean;
  /** What closes this frame: `)` for `$(…)`, a backtick, or nothing at the top level. */
  readonly closer: string;
  depth: number;
  atCommand: boolean;
  role: Role;
  expectIn: boolean;
  nameNext: boolean;
  assignOk: boolean;
}

interface Heredoc {
  readonly word: string;
  readonly tabs: boolean;
}

function newFrame(quoted: boolean, closer: string): Frame {
  return {
    quoted,
    closer,
    depth: 0,
    atCommand: true,
    role: 'none',
    expectIn: false,
    nameNext: false,
    assignOk: false,
  };
}

class ShellLexer {
  private position = 0;
  private lineStart = true;
  private readonly root = newFrame(false, '');
  private readonly stack: Frame[] = [this.root];
  private readonly heredocs: Heredoc[] = [];

  constructor(
    private readonly code: string,
    private readonly sink: Sink,
    private readonly session: boolean,
  ) {}

  run(): void {
    while (this.position < this.code.length) {
      if (this.lineStart) {
        this.lineStart = false;
        if (this.stack.length === 1 && this.startLine()) continue;
      }
      const start = this.position;
      const frame = this.stack[this.stack.length - 1] ?? this.root;
      if (frame.quoted) this.quoted();
      else this.command(frame);
      if (this.position === start) this.emit('plain', this.code[start] ?? '');
    }
  }

  /** A prompt starts a command; in a session, a line without one is program output. */
  private startLine(): boolean {
    const prompt = this.match(PROMPT);
    if (prompt) {
      this.emit('meta', prompt);
      this.root.atCommand = true;
      return true;
    }
    if (!this.session) return false;
    const end = this.code.indexOf('\n', this.position);
    this.emit('plain', this.code.slice(this.position, end < 0 ? this.code.length : end));
    return true;
  }

  private command(frame: Frame): void {
    const { code } = this;
    const at = this.position;
    const char = code[at];
    if (char === '\n') {
      this.endWord(frame);
      this.emit('plain', '\n');
      frame.atCommand = true;
      frame.expectIn = false;
      frame.assignOk = false;
      this.lineStart = !this.readHeredocs();
      return;
    }
    const blank = this.match(BLANK);
    if (blank) {
      this.endWord(frame);
      this.emit('plain', blank);
      return;
    }
    // `#` opens a comment only at the start of a word, so `a#b` and URL fragments stay put.
    if (char === '#' && (at === 0 || COMMENT_AFTER.test(code[at - 1] ?? ''))) {
      this.endWord(frame);
      this.emit('comment', this.match(COMMENT) ?? '#');
      return;
    }
    if (char === '\\') {
      if (code[at + 1] !== '\n') this.part(frame);
      this.emit('plain', code.slice(at, at + 2));
      return;
    }
    if (code.startsWith('<<', at) && !code.startsWith('<<<', at) && this.heredoc(frame)) return;
    const operator = this.match(REDIRECT);
    if (operator) {
      this.endWord(frame);
      this.emit('plain', operator);
      return;
    }
    const separator = this.match(SEPARATOR);
    if (separator) {
      this.endWord(frame);
      this.emit('plain', separator);
      frame.atCommand = true;
      frame.expectIn = false;
      frame.assignOk = false;
      return;
    }
    if (char === '(' || char === ')') {
      this.endWord(frame);
      this.emit('plain', char);
      if (char === '(') frame.depth += 1;
      else if (frame.closer === ')' && frame.depth === 0) this.stack.pop();
      else frame.depth = Math.max(0, frame.depth - 1);
      frame.atCommand = true;
      return;
    }
    if (char === '`') {
      this.emit('plain', '`');
      if (frame.closer === '`') {
        this.endWord(frame);
        this.stack.pop();
      } else {
        this.part(frame);
        this.stack.push(newFrame(false, '`'));
      }
      return;
    }
    if (char === '$') {
      this.part(frame);
      this.dollar('plain', true);
      return;
    }
    if (char === '"') {
      this.part(frame);
      this.emit('string', '"');
      this.stack.push(newFrame(true, ''));
      return;
    }
    if (char === "'") {
      this.part(frame);
      this.emit('string', this.match(SINGLE) ?? "'");
      return;
    }
    this.word(frame);
  }

  private quoted(): void {
    const at = this.position;
    const char = this.code[at];
    if (char === '"') {
      this.emit('string', '"');
      this.stack.pop();
    } else if (char === '\\') this.emit('string', this.code.slice(at, at + 2));
    else if (char === '`') {
      this.emit('plain', '`');
      this.stack.push(newFrame(false, '`'));
    } else if (char === '$') this.dollar('string', false);
    else this.emit('string', this.match(QUOTED_TEXT) ?? char ?? '');
  }

  private dollar(fallback: CodeTokenKind, unquoted: boolean): void {
    const { code } = this;
    const at = this.position;
    if (code.startsWith('$((', at)) {
      this.emitWithVariables(this.match(ARITHMETIC) ?? '$((');
    } else if (code.startsWith('$(', at)) {
      this.emit('plain', '$(');
      this.stack.push(newFrame(false, ')'));
    } else if (unquoted && code.startsWith("$'", at)) {
      this.emit('string', this.match(ANSI_STRING) ?? "$'");
    } else {
      const variable = this.match(VARIABLE);
      this.emit(variable ? 'attr' : fallback, variable ?? '$');
    }
  }

  private word(frame: Frame): void {
    if (frame.role === 'none' && (frame.atCommand || frame.assignOk)) {
      const name = this.match(ASSIGNMENT);
      if (name) {
        frame.role = 'assignment';
        this.emit('attr', name);
        return;
      }
    }
    const at = this.position;
    const text = this.match(WORD) ?? this.code[at] ?? '';
    if (frame.role === 'none' && WORD_END.test(this.code[at + text.length] ?? ' ')) {
      if ((frame.atCommand && KEYWORDS.has(text)) || (frame.expectIn && text === 'in')) {
        this.emit('keyword', text);
        frame.atCommand = LEADS_COMMAND.has(text);
        frame.expectIn = text === 'for' || text === 'case' || text === 'select';
        frame.nameNext = text === 'function';
        frame.assignOk = text === 'export' || text === 'local';
        return;
      }
      if (frame.atCommand && (text === '{' || text === '}' || text === '!')) {
        this.emit('plain', text);
        if (text === '}') frame.atCommand = false;
        return;
      }
    }
    const role = this.part(frame);
    this.emit(role === 'command' || role === 'name' ? 'title' : 'plain', text);
  }

  private heredoc(frame: Frame): boolean {
    HEREDOC.lastIndex = this.position;
    const found = HEREDOC.exec(this.code);
    if (!found) return false;
    const [, operator = '<<', delimiter = '', single, double, bare] = found;
    const quoted = delimiter.trimStart();
    this.endWord(frame);
    this.emit('plain', operator + delimiter.slice(0, delimiter.length - quoted.length));
    this.emit('string', quoted);
    this.heredocs.push({ word: single ?? double ?? bare ?? '', tabs: operator === '<<-' });
    return true;
  }

  /** Reads the bodies of heredocs opened on the line that just ended. */
  private readHeredocs(): boolean {
    const { code, heredocs } = this;
    if (heredocs.length === 0) return false;
    heredocs.forEach((doc, index) => {
      if (index > 0 && code[this.position] === '\n') this.emit('plain', '\n');
      let cursor = this.position;
      let end = code.length;
      while (cursor < code.length) {
        const newline = code.indexOf('\n', cursor);
        const lineEnd = newline < 0 ? code.length : newline;
        const line = code.slice(cursor, lineEnd).replace(/\r$/, '');
        if ((doc.tabs ? line.replace(/^\t+/, '') : line) === doc.word) {
          end = lineEnd;
          break;
        }
        cursor = lineEnd + 1;
      }
      this.emit('string', code.slice(this.position, end));
    });
    heredocs.length = 0;
    return true;
  }

  private part(frame: Frame): Role {
    if (frame.role === 'none') {
      frame.role = frame.nameNext ? 'name' : frame.atCommand ? 'command' : 'argument';
      frame.nameNext = false;
    }
    return frame.role;
  }

  private endWord(frame: Frame): void {
    if (frame.role === 'command' || frame.role === 'name') frame.atCommand = false;
    frame.role = 'none';
  }

  private emitWithVariables(text: string): void {
    let last = 0;
    for (const variable of text.matchAll(VARIABLES)) {
      this.emit('plain', text.slice(last, variable.index));
      this.emit('attr', variable[0]);
      last = variable.index + variable[0].length;
    }
    this.emit('plain', text.slice(last));
  }

  private emit(kind: CodeTokenKind, text: string): void {
    this.sink.push(kind, text);
    this.position += text.length;
  }

  private match(pattern: RegExp): string | undefined {
    pattern.lastIndex = this.position;
    return pattern.exec(this.code)?.[0];
  }
}

/** Shell commands; a `session` (console transcript) colours only the lines after a prompt. */
export function shellTokens(code: string, sink: Sink, session: boolean): void {
  new ShellLexer(code, sink, session).run();
}
