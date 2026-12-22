import { readSound, SOUND_RATE, soundEnd } from './soundChunk';
import { FIRST_LEAD, type FromProcessor, SOUND_PROCESSOR, type ToProcessor } from './soundMessages';
import processorUrl from './soundProcessor.ts?worker&url';

/** At most this often the shell hears how far the sound came. */
const REPORT_MS = 200;
/** The shell takes no longer delay than this. */
const MAX_DELAY_MS = 2_000;
/** After this long without sound the loudspeaker may sleep. */
const SUSPEND_MS = 3_000;
/** After this much more silence all that plays sound is given back. */
const CLOSE_MS = 60_000;
/** What failed is tried again with the first sound after this long. */
const RETRY_MS = 10_000;
/** How often a loudspeaker that does not start is asked for again. */
const ASK_MS = 1_000;
/** Chunks that wait while the audio thread's script loads: half a second. */
const WAITING_LIMIT = 25;

export interface SoundPlayerOptions {
  /** `position`: where the newest sound ends; `delayMs`: from its arrival until it is heard. */
  report(position: number, delayMs: number): void;
  /** Something is wrong with the sound; the window goes on without. */
  warn(reason: string, detail?: unknown): void;
}

/** What plays the sound, from the first chunk until a long pause. */
interface Output {
  readonly context: AudioContext;
  /** Null while its script loads. */
  node: AudioWorkletNode | null;
  readonly waiting: ArrayBuffer[];
  /** When the loudspeaker was last asked for. */
  askedAt: number;
  /** Nothing sounded for a while, so the loudspeaker is not kept awake. */
  isResting: boolean;
}

/**
 * Plays Linux's sound in this window. The page's thread only hands each chunk on to the audio
 * thread, where `SoundBuffer` does the rest, so neither frames nor sound wait for the other.
 */
export class SoundPlayer {
  private output: Output | null = null;
  private isMuted = false;
  private lead = FIRST_LEAD;
  private failedAt = Number.NEGATIVE_INFINITY;
  private heardAt = 0;
  private restTimer: ReturnType<typeof setTimeout> | undefined;
  private reportedAt = Number.NEGATIVE_INFINITY;
  private unreported: number | null = null;
  private reportTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(private readonly options: SoundPlayerOptions) {
    // A browser may start sound only once the person did something in the page.
    const askAgain = () => {
      const { output } = this;
      if (output && !output.isResting && output.context.state !== 'running') ask(output);
    };
    window.addEventListener('pointerdown', askAgain, true);
    window.addEventListener('keydown', askAgain, true);
  }

  /** Takes in one message of the sound's channel. */
  play(message: unknown): void {
    const sound = readSound(message);
    if (!sound) {
      this.options.warn('sound this page cannot read');
      return;
    }
    const now = performance.now();
    // Counted before the samples are handed over, which leaves none here.
    const end = soundEnd(sound);
    if (!this.isMuted) this.hand(sound.samples.buffer as ArrayBuffer, now);
    this.report(end, now);
  }

  /** Muted, what waits to be heard falls silent, and what still comes is not played. */
  setMuted(isMuted: boolean): void {
    if (isMuted === this.isMuted) return;
    this.isMuted = isMuted;
    if (!isMuted || !this.output) return;
    this.output.waiting.length = 0;
    this.output.node?.port.postMessage('hush' satisfies ToProcessor);
  }

  private hand(buffer: ArrayBuffer, now: number): void {
    const output = this.output ?? this.open(now);
    if (!output) return;
    this.heardAt = now;
    this.stir(output, now);
    if (output.node) {
      send(output.node, buffer);
    } else {
      output.waiting.push(buffer);
      if (output.waiting.length > WAITING_LIMIT) output.waiting.shift();
    }
  }

  private report(position: number, now: number): void {
    this.unreported = position;
    if (now - this.reportedAt >= REPORT_MS) this.sendReport();
    // The last sound before a pause is reported too.
    else this.reportTimer ??= setTimeout(() => this.sendReport(), REPORT_MS);
  }

  private sendReport(): void {
    clearTimeout(this.reportTimer);
    this.reportTimer = undefined;
    if (this.unreported === null) return;
    this.reportedAt = performance.now();
    this.options.report(this.unreported, this.delay());
    this.unreported = null;
  }

  /** From sound's arrival here until it is heard, as far as the browser says. */
  private delay(): number {
    const context = this.output?.context;
    const output = context ? (context.baseLatency || 0) + (context.outputLatency || 0) : 0;
    const delay = Math.round((this.lead / SOUND_RATE + output) * 1_000);
    return Math.min(MAX_DELAY_MS, Math.max(0, delay));
  }

  private open(now: number): Output | null {
    if (now - this.failedAt < RETRY_MS) return null;
    let context: AudioContext;
    try {
      context = new AudioContext({ sampleRate: SOUND_RATE, latencyHint: 'interactive' });
    } catch (error) {
      this.fail('no way to play sound here', error);
      return null;
    }
    const output: Output = { context, node: null, waiting: [], askedAt: now, isResting: false };
    this.output = output;
    ask(output);
    this.load(output).catch((error: unknown) => {
      if (this.output === output) this.fail('sound could not be started', error);
    });
    return output;
  }

  private async load(output: Output): Promise<void> {
    const { context } = output;
    await context.audioWorklet.addModule(processorUrl);
    if (this.output !== output) return;
    const node = new AudioWorkletNode(context, SOUND_PROCESSOR, {
      numberOfInputs: 0,
      numberOfOutputs: 1,
      outputChannelCount: [2],
    });
    node.port.onmessage = ({ data }: MessageEvent<FromProcessor>) => {
      if (this.output === output && Number.isFinite(data)) this.lead = data;
    };
    node.onprocessorerror = (event) => {
      if (this.output === output) this.fail('sound broke off', event);
    };
    node.connect(context.destination);
    output.node = node;
    for (const buffer of output.waiting.splice(0)) send(node, buffer);
  }

  private fail(reason: string, error: unknown): void {
    this.failedAt = performance.now();
    this.drop();
    this.options.warn(reason, error);
  }

  /** Sound came: the loudspeaker is needed, and for a while longer. */
  private stir(output: Output, now: number): void {
    if (output.isResting || this.restTimer === undefined) {
      this.restIn(SUSPEND_MS);
      if (output.isResting) ask(output);
      output.isResting = false;
    }
    if (output.context.state !== 'running' && now - output.askedAt >= ASK_MS) ask(output);
  }

  private restIn(milliseconds: number): void {
    clearTimeout(this.restTimer);
    this.restTimer = setTimeout(() => this.rest(), milliseconds);
  }

  /** Lets go of the loudspeaker, and after a longer pause of everything. */
  private rest(): void {
    this.restTimer = undefined;
    const { output } = this;
    if (!output) return;
    const left = SUSPEND_MS - (performance.now() - this.heardAt);
    if (left > 0) {
      this.restIn(left);
    } else if (output.isResting) {
      this.drop();
    } else {
      output.isResting = true;
      output.context.suspend().catch(ignore);
      this.restIn(CLOSE_MS);
    }
  }

  private drop(): void {
    clearTimeout(this.restTimer);
    this.restTimer = undefined;
    this.lead = FIRST_LEAD;
    const { output } = this;
    this.output = null;
    if (!output) return;
    output.node?.disconnect();
    output.context.close().catch(ignore);
  }
}

function send(node: AudioWorkletNode, buffer: ArrayBuffer): void {
  node.port.postMessage(buffer satisfies ToProcessor, [buffer]);
}

function ask(output: Output): void {
  output.askedAt = performance.now();
  output.context.resume().catch(ignore);
}

/** A context that is closing, or a browser that says no: what follows deals with it. */
function ignore(): void {}
