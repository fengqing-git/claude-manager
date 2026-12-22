import { vi } from 'vitest';

/** The browser's sound output in tests: nothing is heard, everything is written down. */
export class FakeAudioContext {
  static all: FakeAudioContext[] = [];
  /** Whether the browser starts sound without the person doing something first. */
  static isAllowed = true;
  static addModule: (url: string) => Promise<void> = async () => {};

  state: AudioContextState = 'suspended';
  readonly baseLatency = 0.01;
  readonly outputLatency = 0.02;
  readonly destination = {};
  readonly audioWorklet = { addModule: vi.fn((url: string) => FakeAudioContext.addModule(url)) };
  readonly resume = vi.fn(async () => {
    if (FakeAudioContext.isAllowed) this.state = 'running';
  });
  readonly suspend = vi.fn(async () => {
    this.state = 'suspended';
  });
  readonly close = vi.fn(async () => {
    this.state = 'closed';
  });

  constructor(readonly options?: AudioContextOptions) {
    FakeAudioContext.all.push(this);
  }
}

export class FakeAudioWorkletNode {
  static all: FakeAudioWorkletNode[] = [];

  readonly port = {
    postMessage: vi.fn(),
    onmessage: null as ((event: { data: unknown }) => void) | null,
  };
  onprocessorerror: ((event: Event) => void) | null = null;
  readonly connect = vi.fn();
  readonly disconnect = vi.fn();

  constructor(
    readonly context: FakeAudioContext,
    readonly name: string,
    readonly options?: AudioWorkletNodeOptions,
  ) {
    FakeAudioWorkletNode.all.push(this);
  }
}

/** Puts them in the browser's place, until `vi.unstubAllGlobals`. */
export function stubAudio(): void {
  FakeAudioContext.all = [];
  FakeAudioContext.isAllowed = true;
  FakeAudioContext.addModule = async () => {};
  FakeAudioWorkletNode.all = [];
  vi.stubGlobal('AudioContext', FakeAudioContext);
  vi.stubGlobal('AudioWorkletNode', FakeAudioWorkletNode);
}
