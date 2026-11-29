// The developer switches of the chat view's second batch, shared by the scripted bridge of every
// chat tab: one-off failures of the `@` list and of a fill, what the CLI says to `/fast`, which
// output styles it offers, and how the account is billed.

/** What the CLI answers to `/fast`: its usual words, a refusal, or nothing at all. */
export type MockFastMode = 'ok' | 'refused' | 'silent';
/** What `/config` offers as output styles: the full list, a locked row, or the five built in. */
export type MockStyleList = 'ok' | 'locked' | 'partial';

export interface MockChatSwitchState {
  fastMode: MockFastMode;
  outputStyles: MockStyleList;
  /** The account pays by usage: its `usage` readings have no rate-limit window. */
  isBilledByUsage: boolean;
}

export class MockChatSwitches {
  private state: MockChatSwitchState = {
    fastMode: 'ok',
    outputStyles: 'ok',
    isBilledByUsage: false,
  };
  private isFileListFailDue = false;
  private isFileListPartialDue = false;
  private isFillBlockDue = false;
  private readonly listeners = new Set<() => void>();

  get current(): MockChatSwitchState {
    return { ...this.state };
  }

  /** Changes the lasting switches; every open chat tab hears of it. */
  set(change: Partial<MockChatSwitchState>): void {
    this.state = { ...this.state, ...change };
    for (const listener of [...this.listeners]) listener();
  }

  onChange(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => void this.listeners.delete(listener);
  }

  /** The next `list_files` fails. */
  failNextFileList(): void {
    this.isFileListFailDue = true;
  }

  takeFileListFailure(): boolean {
    const isDue = this.isFileListFailDue;
    this.isFileListFailDue = false;
    return isDue;
  }

  /** The next `list_files` is cut short. */
  partialNextFileList(): void {
    this.isFileListPartialDue = true;
  }

  takeFileListCut(): boolean {
    const isDue = this.isFileListPartialDue;
    this.isFileListPartialDue = false;
    return isDue;
  }

  /** A dialog in the terminal keeps the next prompt with a mention out of the box. */
  blockNextFill(): void {
    this.isFillBlockDue = true;
  }

  takeFillBlock(): boolean {
    const isDue = this.isFillBlockDue;
    this.isFillBlockDue = false;
    return isDue;
  }
}
