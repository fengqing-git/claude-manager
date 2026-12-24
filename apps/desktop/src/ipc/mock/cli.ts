// What the mock plays of Claude Code itself, beside its terminal: the permission mode its footer
// shows, the prompts its session holds, and its input box.

export type MockCliMode =
  | 'default'
  | 'acceptEdits'
  | 'plan'
  | 'auto'
  | 'bypassPermissions'
  | 'dontAsk';

/** What Shift+Tab walks through; full access joins only a session launched with it. */
const CYCLE: readonly MockCliMode[] = ['default', 'acceptEdits', 'plan', 'auto'];

const LAUNCH_MODES: Record<string, MockCliMode> = {
  default: 'default',
  manual: 'default',
  acceptEdits: 'acceptEdits',
  plan: 'plan',
  auto: 'auto',
  bypassPermissions: 'bypassPermissions',
  dontAsk: 'dontAsk',
};

/** The mode a starting `claude` is asked for on its command line; null leaves the CLI's own. */
export function readLaunchMode(args: readonly string[]): MockCliMode | null {
  if (args.includes('--dangerously-skip-permissions')) return 'bypassPermissions';
  const at = args.indexOf('--permission-mode');
  const value = at < 0 ? undefined : args[at + 1];
  return value === undefined ? null : (LAUNCH_MODES[value] ?? null);
}

/** A prompt entered at the terminal: its text as the box held it, and the images it attached. */
export interface TypedPrompt {
  text: string;
  images: number;
}

/** What `$.prompt.fill` comes to: the box took the text, or why it did not. */
export type MockFillOutcome = 'filled' | 'dialog' | 'draft' | 'no_composer';

/** The input box of the `claude` that runs a session. */
export interface MockComposer {
  fill(text: string, mode: 'replace' | 'append'): MockFillOutcome;
}

export class MockCliSession {
  private current: MockCliMode = 'default';
  private canBypass = false;
  private readonly prompts: string[] = [];
  private readonly modeListeners = new Set<() => void>();
  private composer: MockComposer | null = null;

  get mode(): MockCliMode {
    return this.current;
  }

  /** The person's prompts, in the order the session took them. */
  said(): readonly string[] {
    return this.prompts;
  }

  /** A `claude` starts in the mode its command line asks for. */
  launch(mode: MockCliMode | null): void {
    this.canBypass = mode === 'bypassPermissions';
    this.setMode(mode ?? 'default');
  }

  setMode(mode: MockCliMode): void {
    if (mode === this.current) return;
    this.current = mode;
    for (const listener of [...this.modeListeners]) listener();
  }

  /** Shift+Tab: the next mode of the cycle. */
  cycle(): void {
    const order = this.canBypass ? [...CYCLE, 'bypassPermissions' as const] : CYCLE;
    const at = order.indexOf(this.current);
    this.setMode(order[(at + 1) % order.length] ?? 'default');
  }

  onModeChange(listener: () => void): () => void {
    this.modeListeners.add(listener);
    return () => void this.modeListeners.delete(listener);
  }

  /** A prompt entered at the terminal. */
  typed(prompt: TypedPrompt): void {
    this.prompts.push(prompt.text);
  }

  /** The `claude` of this session shows its box; the returned function takes it away again. */
  attachComposer(composer: MockComposer): () => void {
    this.composer = composer;
    return () => {
      if (this.composer === composer) this.composer = null;
    };
  }

  /** `$.prompt.fill`: writes the box of the session's `claude`, which Enter then submits. */
  fill(text: string, mode: 'replace' | 'append'): MockFillOutcome {
    return this.composer?.fill(text, mode) ?? 'no_composer';
  }
}
