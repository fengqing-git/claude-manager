import { SoundBuffer } from './soundBuffer';
import { readSound, SOUND_RATE } from './soundChunk';
import { type FromProcessor, SOUND_PROCESSOR, type ToProcessor } from './soundMessages';

// The audio thread's own script, which `soundPlayer.ts` loads. It is built alone, for a place
// without a document and without much else a page has: import only what needs none of it.

declare class AudioWorkletProcessor {
  readonly port: MessagePort;
}

declare function registerProcessor(name: string, processor: new () => AudioWorkletProcessor): void;

/** How often the page hears how long sound waits here, while some comes. */
const REPORT_FRAMES = SOUND_RATE / 5;

class SoundProcessor extends AudioWorkletProcessor {
  private readonly buffer = new SoundBuffer();
  private hasNews = false;
  private sinceReport = REPORT_FRAMES;

  constructor() {
    super();
    this.port.onmessage = ({ data }: MessageEvent<ToProcessor>) => {
      if (data === 'hush') {
        this.buffer.hush();
        return;
      }
      const sound = readSound(data);
      if (!sound) return;
      this.buffer.push(sound.position, sound.samples);
      this.hasNews = true;
    };
  }

  process(_inputs: Float32Array[][], outputs: Float32Array[][]): boolean {
    const [left, right] = outputs[0] ?? [];
    if (left && right) {
      this.buffer.pull(left, right);
      this.report(left.length);
    }
    return true;
  }

  private report(frames: number): void {
    this.sinceReport += frames;
    if (!this.hasNews || this.sinceReport < REPORT_FRAMES) return;
    this.hasNews = false;
    this.sinceReport = 0;
    this.port.postMessage(this.buffer.lead satisfies FromProcessor);
  }
}

registerProcessor(SOUND_PROCESSOR, SoundProcessor);
