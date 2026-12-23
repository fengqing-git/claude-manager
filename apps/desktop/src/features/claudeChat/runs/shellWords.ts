// A shell line taken apart the way a shell does it: words without their quotes, what parts one
// command from the next, the files output goes to, a heredoc's text, and the commands inside
// `$(…)`. PowerShell reads the same way as far as this needs it.

/** What one command is given, wherever it stands. */
export interface Given {
  words: string[];
  /** Files its output goes to. */
  writes: string[];
  /** The text a heredoc gives it to read. */
  input: string | null;
}

/** One command, from one operator to the next. */
export interface Piece extends Given {
  /** Where it begins in the line; inside parentheses, where the first of them opens. */
  from: number;
  /** What parts it from the next one: `&&`, `||`, `;`, the end of its line. */
  end: string;
}

export interface TakenApart {
  pieces: readonly Piece[];
  /** The commands inside its words: `$(…)`, backquotes, `<(…)`. */
  inner: readonly Piece[];
  /** False when a quote, a parenthesis or a heredoc never ends, so some of it may be misread. */
  isWhole: boolean;
}

interface Heredoc {
  piece: Piece;
  end: string;
  isQuoted: boolean;
}

/** What a command inside a word leaves of it. */
export const SUBSTITUTED = '$(…)';
const BREAKS = /[\s;|&()<>]/;
const OPERATOR = /^(?:&&|\|\||[;|&])/;
const REDIRECT = /^(?:&>>?|<<<|<<-?|>>|>\||[<>]&|[<>])/;
/** Another output, or none at all: no file. */
const NO_FILE = /^(?:\/dev\/(?:null|stdout|stderr|tty|fd\/\d+)|nul|\$null)$/i;
/** A line that goes on in the next one; PowerShell's ends in a backquote. */
const CONTINUED = /^[\\`]\r?\n/;
/** How a Windows path reads so far: `C:\work`, `.\src`, `$env:TEMP\a`. */
const WINDOWS_PATH = /^(?:[A-Za-z]:|[$\w:. ~-]*\\)[^"'`;|&<>]*$/;
/** A folder's name alone, as in `src\`. */
const FOLDER = /^[^/\\"'`;|&<>()*?=,]+$/;
/** What stands behind the backslash such a path ends in; `foo\|bar` is a pattern, no folder. */
const ENDS = { path: /^(?:[;|&<>)]|\r?\n)/, folder: /^(?:;|[|&](?:[\s&]|$)|\r?\n\S)/ };
const QUOTED_ENDS = { path: /^"(?:[\s;|&<>),]|$)/, folder: /^"\s*(?:[;|&\r\n]|$)/ };
/** The longest path Windows takes as it is; no longer text is looked at for one. */
const MAX_PATH_CHARS = 260;
/** Commands inside commands, so deep at most: past it the line counts as not read whole. */
const MAX_DEPTH = 40;
/** They are given a `\;` as it is: the end of commands of their own, a separator, a text. */
const TAKES_END =
  /^(?:-(?:exec|ok)(?:dir)?|-[xX]|--exec(?:-batch)?|tmux|g?awk|cut|sort|paste|join|column|tr|echo|printf)$/;
/** They stand before `((…))`, which counts and runs nothing. */
const BEFORE_COUNT = /^(?:if|elif|while|until|for|then|do|else|!|\))$/;

const blank = (): Piece => ({ from: -1, end: '', words: [], writes: [], input: null });
const isEmpty = ({ words, writes }: Piece) => words.length === 0 && writes.length === 0;

class Reader {
  readonly inner: Piece[] = [];
  isWhole = true;
  private at = 0;
  private wasQuoted = false;
  private heredocs: Heredoc[] = [];

  constructor(
    private readonly text: string,
    private level = 0,
  ) {}

  /** The commands up to the end, or up to the `)` that closes the one they are in. */
  read(isNested = false): Piece[] {
    if (this.isTooDeep()) return [];
    this.level += 1;
    const pieces = this.pieces(isNested);
    this.level -= 1;
    return pieces;
  }

  private isTooDeep(): boolean {
    if (this.level < MAX_DEPTH) return false;
    this.isWhole = false;
    this.at = this.text.length;
    return true;
  }

  private pieces(isNested: boolean): Piece[] {
    const pieces: Piece[] = [];
    let piece = blank();
    let takesEnd = false;
    let depth = 0;
    let opened = 0;
    let isClosed = !isNested;
    const begin = () => {
      if (piece.from < 0) piece.from = depth > 0 ? opened : this.at;
    };
    const end = (sign: string) => {
      piece.end = sign;
      if (!isEmpty(piece)) pieces.push(piece);
      piece = blank();
      takesEnd = false;
    };
    while (this.at < this.text.length) {
      const char = this.text.charAt(this.at);
      if (this.isTop(piece, takesEnd)) {
        begin();
        piece.words.push(char);
        this.at += 1;
      } else if (this.isContinued()) continue;
      else if (char === '\n') {
        this.at += 1;
        end(char);
        this.takeHeredocs();
      } else if (/\s/.test(char)) {
        this.at += 1;
      } else if (char === '#') {
        this.line(false);
      } else if (isTest(piece) && BREAKS.test(char)) {
        this.at += 1;
      } else if (char === ')') {
        this.at += 1;
        end(char);
        if (isNested && depth === 0) {
          isClosed = true;
          break;
        }
        // What stands behind it, as in `(a; b) > a.log`, is about what stood inside.
        begin();
        piece.words.push(')');
        depth -= 1;
      } else if (char === '(') {
        const isCount = this.isNext('((') && piece.words.every((word) => BEFORE_COUNT.test(word));
        if (isCount && this.counted() !== null) continue;
        if (depth <= 0) opened = this.at;
        this.at += 1;
        depth += 1;
        end(char);
      } else if (char === '<' || char === '>' || this.isNext('&>')) {
        begin();
        this.redirect(piece);
      } else if (/[;|&]/.test(char)) {
        const sign = OPERATOR.exec(this.text.slice(this.at, this.at + 2))?.[0] ?? char;
        this.at += sign.length;
        end(sign);
      } else {
        begin();
        const word = this.word(takesEnd);
        if (word === null) continue;
        piece.words.push(word);
        if (TAKES_END.test(word)) takesEnd = true;
      }
    }
    const isWaiting = !isNested && this.heredocs.length > 0;
    if (!isClosed || depth > 0 || isTest(piece) || isWaiting) this.isWhole = false;
    end('');
    return pieces;
  }

  /** Only the commands a text runs as it is written down, as an unquoted heredoc does. */
  readText(): Piece[] {
    if (this.isTooDeep()) return [];
    while (this.at < this.text.length) {
      const char = this.text.charAt(this.at);
      if (char === '\\') this.at += 2;
      else if (char === '$') this.dollar();
      else if (char === '`') this.backquoted();
      else this.at += 1;
    }
    return this.inner;
  }

  private isNext(text: string): boolean {
    return this.text.startsWith(text, this.at);
  }

  /** Past the end of a line that goes on in the next one. */
  private isContinued(): boolean {
    if (!/[\\`]/.test(this.next())) return false;
    const sign = CONTINUED.exec(this.text.slice(this.at, this.at + 3))?.[0] ?? '';
    this.at += sign.length;
    return sign !== '';
  }

  /** `cd \` goes to the top of a Windows drive: what follows is another command. */
  private isTop({ words }: Piece, takesEnd: boolean): boolean {
    if (this.next() !== '\\') return false;
    const next = this.text.slice(this.at, this.at + 3);
    if (next.startsWith('\\;')) return !takesEnd;
    return /^\\\r?\n/.test(next) && /^(?:cd|sl|set-location)$/i.test(words.at(-1) ?? '');
  }

  /** A Windows path may end in a backslash, which takes no meaning from what stands behind it. */
  private isPathEnd(read: string, ends: typeof ENDS, takesEnd: boolean): boolean {
    if (this.next() !== '\\' || read.length > MAX_PATH_CHARS) return false;
    const next = this.text.slice(this.at + 1, this.at + 4);
    if (ends.path.test(next) && WINDOWS_PATH.test(read)) return true;
    return !takesEnd && ends.folder.test(next) && FOLDER.test(read);
  }

  private keep(pieces: readonly Piece[]): void {
    for (const piece of pieces) this.inner.push(piece);
  }

  /** The commands inside a text that is no command itself. */
  private inside(text: string): void {
    const reader = new Reader(text, this.level + 1);
    this.keep(reader.readText());
    if (!reader.isWhole) this.isWhole = false;
  }

  /** What is left of the line; the line's end goes with it only where asked. */
  private line(isWithEnd: boolean): string {
    const found = this.text.indexOf('\n', this.at);
    const until = found < 0 ? this.text.length : found;
    const line = this.text.slice(this.at, until);
    this.at = isWithEnd ? until + 1 : until;
    return line;
  }

  private redirect(piece: Piece): void {
    if (this.isNext('<(') || this.isNext('>(')) {
      this.at += 2;
      this.keep(this.read(true));
      piece.words.push(SUBSTITUTED);
      return;
    }
    const sign = REDIRECT.exec(this.text.slice(this.at, this.at + 3))?.[0] ?? '>';
    this.at += sign.length;
    while (this.isContinued() || /[ \t]/.test(this.next())) {
      if (/[ \t]/.test(this.next())) this.at += 1;
    }
    const target = this.word() ?? '';
    if (sign === '<<<') piece.input = target;
    else if (sign.startsWith('<<')) {
      // `<<\E` is `<<'E'`.
      const end = target.replaceAll('\\', '');
      this.heredocs.push({ piece, end, isQuoted: this.wasQuoted || end !== target });
    } else if (sign.includes('>') && target !== '' && !NO_FILE.test(target)) {
      const isOutput = sign.endsWith('&') && /^(?:\d+|-)$/.test(target);
      if (!isOutput) piece.writes.push(target);
    }
  }

  private takeHeredocs(): void {
    for (const { piece, end, isQuoted } of this.heredocs.splice(0)) {
      const lines: string[] = [];
      let isEnded = false;
      while (!isEnded && this.at < this.text.length) {
        const line = this.line(true);
        isEnded = line.trim() === end;
        if (!isEnded) lines.push(line);
      }
      if (!isEnded) this.isWhole = false;
      piece.input = lines.join('\n');
      if (!isQuoted) this.inside(piece.input);
    }
  }

  /** One word; null for the number of the output before a `>`. */
  private word(takesEnd = false): string | null {
    let word = '';
    this.wasQuoted = false;
    while (this.at < this.text.length) {
      const char = this.text.charAt(this.at);
      if (this.isPathEnd(word, ENDS, takesEnd)) {
        word += char;
        this.at += 1;
        break;
      }
      if (this.isContinued()) continue;
      if (char === '(' && word.endsWith('=')) {
        // `files=(a b c)` names a list, and runs only what is inside `$(…)`.
        this.at += 1;
        this.read(true);
        word += SUBSTITUTED;
      } else if (BREAKS.test(char)) break;
      else if (char === '\\') word += this.escaped(false);
      else if (char === "'" || char === '"') {
        const quoted = char === '"' ? this.double(takesEnd) : this.single(word.endsWith('$'));
        word += quoted;
        this.wasQuoted = true;
      } else if (char === '$') word += this.dollar();
      else if (char === '`') word += this.backquoted();
      else {
        word += char;
        this.at += 1;
      }
    }
    const isOutput = !this.wasQuoted && /^(?:\d+|\*)$/.test(word) && /[<>]/.test(this.next());
    return isOutput ? null : word;
  }

  private next(): string {
    return this.text.charAt(this.at);
  }

  private escaped(isInQuotes: boolean): string {
    const next = this.text.charAt(this.at + 1);
    this.at += 2;
    if (next === '\n') return '';
    // Where a shell would take the backslash off a letter, it is a Windows path's.
    const isKept = isInQuotes ? !/[$`"\\]/.test(next) : /^[\w.-]?$/.test(next);
    return isKept ? `\\${next}` : next;
  }

  /** To the quote that closes it; in `$'…'` a backslash keeps one from closing. */
  private single(isAnsi: boolean): string {
    const from = this.at + 1;
    let end = from;
    while (end < this.text.length && this.text.charAt(end) !== "'") {
      end += isAnsi && this.text.charAt(end) === '\\' ? 2 : 1;
    }
    if (end >= this.text.length) this.isWhole = false;
    this.at = end + 1;
    return this.text.slice(from, end);
  }

  private double(takesEnd: boolean): string {
    let text = '';
    this.at += 1;
    for (;;) {
      const char = this.next();
      if (char === '') this.isWhole = false;
      if (char === '' || char === '"') {
        this.at += 1;
        return text;
      }
      const isPathEnd = this.isPathEnd(text, QUOTED_ENDS, takesEnd);
      if (char === '\\' && !isPathEnd) text += this.escaped(true);
      else if (char === '$') text += this.dollar();
      else if (char === '`') text += this.backquoted();
      else {
        text += char;
        this.at += 1;
      }
    }
  }

  /** `$(…)` runs something, `$((…))` counts, `${…}` and `$x` stand for a value. */
  private dollar(): string {
    if (this.isNext('$((')) {
      this.at += 1;
      const count = this.counted();
      if (count !== null) return `$${count}`;
      this.at -= 1;
    }
    if (this.isNext('$(')) {
      this.at += 2;
      this.keep(this.read(true));
      return SUBSTITUTED;
    }
    this.at += 1;
    if (this.next() !== '{') return '$';
    const end = this.closing('{', '}');
    if (end === null) this.isWhole = false;
    return `$${this.enclosed(end ?? this.text.length - 1)}`;
  }

  /** `((…))`; null, and nothing read, for one shell inside another: `((a; b) | c)`. */
  private counted(): string | null {
    const end = this.closing('(', ')');
    return end !== null && this.text.startsWith('))', end - 1) ? this.enclosed(end) : null;
  }

  /** Where the bracket that opens here is closed; null when it never is. */
  private closing(open: string, close: string): number | null {
    let depth = 0;
    for (let at = this.at; at < this.text.length; at += 1) {
      const char = this.text.charAt(at);
      if (char === open) depth += 1;
      else if (char === close) depth -= 1;
      if (depth === 0) return at;
    }
    return null;
  }

  /** From one bracket to the one that closes it; what is inside `$(…)` in between still runs. */
  private enclosed(end: number): string {
    const text = this.text.slice(this.at, end + 1);
    this.at = end + 1;
    this.inside(text.slice(1, -1));
    return text;
  }

  private backquoted(): string {
    let end = this.at + 1;
    while (end < this.text.length && this.text.charAt(end) !== '`') {
      end += this.text.charAt(end) === '\\' ? 2 : 1;
    }
    if (end >= this.text.length) {
      this.isWhole = false;
      this.at += 1;
      return '`';
    }
    const reader = new Reader(this.text.slice(this.at + 1, end).replaceAll('\\`', '`'), this.level);
    this.keep(reader.read());
    this.keep(reader.inner);
    if (!reader.isWhole) this.isWhole = false;
    this.at = end + 1;
    return SUBSTITUTED;
  }
}

/** Inside `[[ … ]]`, `&&` and `<` compare. */
function isTest({ words }: Piece): boolean {
  return words[0] === '[[' && words.at(-1) !== ']]';
}

export function takeApart(command: string): TakenApart {
  const reader = new Reader(command);
  const pieces = reader.read();
  return { pieces, inner: reader.inner, isWhole: reader.isWhole };
}
