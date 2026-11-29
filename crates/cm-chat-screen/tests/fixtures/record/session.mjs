// The mock Claude Code driven through the chat feature's scripted session on a virtual clock,
// taping every byte it writes with a checkpoint after every key and every timer: the session the
// tapes `session-*` hold, as steps, so that a resize can go in after any of them.

const MODES = {
  default: 'default',
  acceptEdits: 'acceptEdits',
  plan: 'plan',
  auto: 'auto',
  bypassPermissions: 'bypass',
};

const ACCOUNT = {
  name: 'mock',
  command: 'claude',
  email: null,
  proxyName: 'proxy',
  exitIp: '203.0.113.7',
};

/** What the mock's chat bridge prints for the slash commands it knows, in the CLI's words. */
function commandText(line) {
  switch (line) {
    case '/effort ultracode on':
      return 'Ultracode on (this session only): dynamic workflows on every task. Effort stays xhigh.';
    case '/effort ultracode off':
      return 'Ultracode off. Effort stays xhigh.';
    case '/effort ultracode refused':
      return 'Ultracode needs dynamic workflows enabled in /config.';
    case '/fast on':
      return 'Fast mode ON';
    case '/fast off':
      return 'Fast mode OFF';
    case '/fast refused':
      return 'Fast mode requires usage credits';
    default:
      return null;
  }
}

const paste = (text) => `\x1b[200~${text}\x1b[201~`;

export class Tape {
  constructor(name, cols, rows) {
    Object.assign(this, { name, cols, rows, events: [] });
  }

  output(text) {
    if (text.length > 0) this.events.push({ o: Buffer.from(text, 'utf8') });
  }

  resize(cols, rows) {
    this.events.push({ r: [cols, rows] });
  }

  checkpoint(label, expect) {
    this.events.push(expect ? { c: label, expect } : { c: label });
  }
}

export class MockSession {
  constructor(mock, tape) {
    Object.assign(this, { tape, cols: tape.cols, rows: tape.rows, now: 0, sequence: 0 });
    this.timers = [];
    this.session = new mock.MockCliSession();
    this.session.onCommand(commandText);
    const context = {
      write: (text) => tape.output(text),
      exit: () => {},
      schedule: (milliseconds, task) => {
        this.timers.push({ at: this.now + milliseconds, order: this.sequence++, task });
      },
      columns: () => this.cols,
      cwd: '/home/user/project',
      account: ACCOUNT,
    };
    this.program = mock.createClaudeProgram(context, null, this.session);
  }

  mode() {
    return MODES[this.session.mode];
  }

  /** Runs every timer due, in order, with a checkpoint after each. */
  settle(label, expectIdle = {}) {
    let tick = 0;
    while (this.timers.length > 0) {
      this.timers.sort((one, other) => one.at - other.at || one.order - other.order);
      const timer = this.timers.shift();
      this.now = timer.at;
      timer.task();
      tick += 1;
      const isLast = this.timers.length === 0;
      this.tape.checkpoint(`${label} +${tick}`, isLast ? { mode: this.mode(), ...expectIdle } : undefined);
    }
  }

  start() {
    this.program.start();
    this.tape.checkpoint('startup', { mode: this.mode() });
    this.settle('startup');
  }

  key(text, label, { expect = {}, box = true } = {}) {
    this.program.input(text);
    this.tape.checkpoint(label, { ...(box ? { mode: this.mode() } : {}), ...expect });
    this.settle(label);
  }

  prompt(text, label, expectIdle) {
    this.program.input(paste(text));
    this.tape.checkpoint(`${label}: pasted`, { mode: this.mode() });
    this.program.input('\r');
    this.tape.checkpoint(`${label}: entered`);
    this.settle(label, expectIdle);
  }

  /** The terminal changes size, then the program hears of it and redraws what it redraws. */
  resize(cols, rows, label) {
    Object.assign(this, { cols, rows });
    this.tape.resize(cols, rows);
    this.tape.checkpoint(`${label}: resized, before the redraw`, { beforeRedraw: true });
    this.program.resize();
    this.tape.checkpoint(`${label}: redrawn`);
    this.settle(label);
  }
}

const tall = Array.from({ length: 30 }, (_, index) => `pasted line ${index + 1}`).join('\n');

/** The chat feature's whole repertoire against the mock, one step at a time. */
export const STEPS = [
  (s) => s.start(),
  ...[...'hello'].map((character) => (s) => s.key(character, `type ${character}`)),
  (s) => s.key('\x7f', 'backspace 1'),
  (s) => s.key('\x7f', 'backspace 2'),
  (s) => s.key(paste(' world\nsecond line'), 'bracketed paste of two lines'),
  (s) => s.key('\x03', 'ctrl-c clears the box'),
  ...[1, 2, 3, 4].map((press) => (s) => s.key('\x1b[Z', `shift+tab ${press}`)),
  (s) => s.key(paste('/model'), 'paste /model'),
  (s) =>
    s.key('\r', 'model dialog open', {
      box: false,
      expect: { models: ['Opus 5.5', 'Sonnet 5.5', 'Fable 5.2', 'Haiku 5.5'] },
    }),
  (s) => s.key('\x1b', 'model dialog cancelled', { expect: { models: [] } }),
  (s) => s.key(paste('/tmp/cm-images/shot.png'), 'image path pasted', { expect: { imagesAtLeast: 1 } }),
  (s) => s.key(paste(' what is this'), 'words after the image', { expect: { imagesAtLeast: 1 } }),
  (s) => s.key('\r', 'image prompt entered', { box: false }),
  (s) => s.key(paste('/tmp/cm-images/a.png'), 'first of two images', { expect: { imagesAtLeast: 1 } }),
  (s) => s.key(paste('/tmp/cm-images/b.jpeg'), 'second of two images', { expect: { imagesAtLeast: 2 } }),
  (s) => s.key('\x03', 'ctrl-c drops both images'),
  (s) => s.prompt('請解釋這個專案的結構 😀🚀 好嗎', 'cjk and emoji prompt'),
  (s) => s.prompt('/effort ultracode on', 'ultracode on', { ultracode: 'on' }),
  (s) => s.prompt('/effort ultracode off', 'ultracode off', { ultracode: 'off' }),
  (s) =>
    s.prompt('/effort ultracode refused', 'ultracode refused', {
      ultracode: 'refused:Ultracode needs dynamic workflows enabled in /config.',
    }),
  (s) => s.prompt('/fast on', 'fast on', { fast: 'on' }),
  (s) => s.prompt('/fast refused', 'fast refused', { fastRefusal: 'Fast mode requires usage credits' }),
  (s) => s.prompt('/fast off', 'fast off', { fast: 'off' }),
  ...[
    'what is my ip',
    'explain this codebase',
    '/help',
    'which proxy do I use',
    '這個資料夾有什麼',
    'one more question about the layout of src and tests',
    '/status',
    'and the network?',
  ].map((words, index) => (s) => s.prompt(words, `long session ${index + 1}`)),
  (s) => s.key(paste(tall), 'a paste taller than the screen'),
  (s) => s.key('\x03', 'ctrl-c after the tall paste'),
  (s) => s.key('\x1b[Z', 'shift+tab after scrolling'),
];
