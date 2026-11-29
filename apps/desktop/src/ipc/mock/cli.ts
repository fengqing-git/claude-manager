// What the mock plays of Claude Code itself, beside its terminal: the permission mode its footer
// shows, the prompts its session holds, its input box, a prompt it drops, and the settings fast
// mode and output styles are kept in. A tab's chat bridge and its `claude` share one session,
// found by the rendezvous the bridge named.

export type MockCliMode = 'default' | 'acceptEdits' | 'plan' | 'auto' | 'bypassPermissions';

/** What Shift+Tab walks through; full access joins only a session launched with it. */
const CYCLE: readonly MockCliMode[] = ['default', 'acceptEdits', 'plan', 'auto'];

const LAUNCH_MODES: Record<string, MockCliMode> = {
  default: 'default',
  manual: 'default',
  acceptEdits: 'acceptEdits',
  plan: 'plan',
  auto: 'auto',
  bypassPermissions: 'bypassPermissions',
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

/** What the CLI prints for a slash command entered at the terminal; null when the mock has no word. */
export type MockCommandHandler = (line: string) => string | null;

export class MockCliSession {
  private current: MockCliMode = 'default';
  private canBypass = false;
  private readonly prompts: string[] = [];
  private readonly modeListeners = new Set<() => void>();
  private readonly typedListeners = new Set<(prompt: TypedPrompt) => void>();
  private composer: MockComposer | null = null;
  private commands: MockCommandHandler | null = null;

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

  /** An approved plan takes the session out of plan mode. */
  leavePlan(): void {
    if (this.current === 'plan') this.setMode('default');
  }

  onModeChange(listener: () => void): () => void {
    this.modeListeners.add(listener);
    return () => void this.modeListeners.delete(listener);
  }

  /** A prompt the plugin submitted entered the session. */
  submitted(text: string): void {
    this.prompts.push(text);
  }

  /** A prompt entered at the terminal; the bridge hears of it, as the plugin would. */
  typed(prompt: TypedPrompt): void {
    this.prompts.push(prompt.text);
    for (const listener of [...this.typedListeners]) listener(prompt);
  }

  onTyped(listener: (prompt: TypedPrompt) => void): () => void {
    this.typedListeners.add(listener);
    return () => void this.typedListeners.delete(listener);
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

  /** The bridge hears of slash commands entered at the terminal, as the plugin's hook would. */
  onCommand(handler: MockCommandHandler): () => void {
    this.commands = handler;
    return () => {
      if (this.commands === handler) this.commands = null;
    };
  }

  /** A slash command entered at the terminal. */
  ran(line: string): string | null {
    return this.commands?.(line) ?? null;
  }
}

/** Claude Code in every account of the mock. */
export class MockCli {
  private readonly sessions = new Map<string, MockCliSession>();
  private isSubmitFailDue = false;
  /** The accounts whose user settings hold `fastMode: true`. */
  private readonly fastAccounts = new Set<string>();
  /** The output style each folder's `.claude/settings.local.json` names. */
  private readonly styles = new Map<string, string>();

  /** The next prompt, entered in the box or submitted by the plugin, is dropped: no turn starts. */
  failNextSubmit(): void {
    this.isSubmitFailDue = true;
  }

  /** True once after `failNextSubmit`. */
  takeSubmitFailure(): boolean {
    const isDue = this.isSubmitFailDue;
    this.isSubmitFailDue = false;
    return isDue;
  }

  /** The session a chat bridge opens for the `claude` it will meet at `rendezvous`. */
  open(rendezvous: string): MockCliSession {
    const session = new MockCliSession();
    this.sessions.set(rendezvous, session);
    return session;
  }

  /** The session of the bridge that named `rendezvous`; one of its own for a plain `claude`. */
  join(rendezvous: string | null): MockCliSession {
    return (
      (rendezvous === null ? undefined : this.sessions.get(rendezvous)) ?? new MockCliSession()
    );
  }

  close(rendezvous: string): void {
    this.sessions.delete(rendezvous);
  }

  /** Every chat tab's session, in the order the tabs opened. */
  openSessions(): MockCliSession[] {
    return [...this.sessions.values()];
  }

  /** Fast mode lasts across sessions: `/fast on` writes it to the account's user settings. */
  isFast(account: string): boolean {
    return this.fastAccounts.has(account);
  }

  setFast(account: string, isOn: boolean): void {
    if (isOn) this.fastAccounts.add(account);
    else this.fastAccounts.delete(account);
  }

  /** The style `/output-style` saved for `folder`; null for the default. */
  outputStyle(folder: string): string | null {
    return this.styles.get(folder) ?? null;
  }

  setOutputStyle(folder: string, name: string | null): void {
    if (name === null) this.styles.delete(folder);
    else this.styles.set(folder, name);
  }
}
