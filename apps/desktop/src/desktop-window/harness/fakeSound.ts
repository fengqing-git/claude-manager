import type { PageLanguage, Platform, SoundMessage } from '../protocol';
import { SOUND_RATE } from '../sound/soundChunk';
import type { SoundHost } from '../sound/windowSound';
import { encodeSound } from './soundEncoder';

/** What Linux sends at once: 20 ms. */
const CHUNK_FRAMES = 960;
const CHUNK_MS = 20;
const PITCH = 440;
/** One in two hundred of full scale: faint, for whoever sits at this computer. */
const LOUDNESS = 160;

/** The shell's side of the sound: what the button shows and, only when asked for, a faint tone. */
export class FakeSoundHost implements SoundHost {
  private onSound: (message: unknown) => void = () => {};
  private isMuted = false;
  private isAudible = false;
  private sent = 0;

  constructor(
    private readonly options: {
      platform: Platform;
      language: PageLanguage;
      say(message: SoundMessage): void;
      note(what: string): void;
    },
  ) {}

  async attach(onSound: (message: unknown) => void): Promise<void> {
    this.onSound = onSound;
  }

  async report(position: number, delayMs: number): Promise<void> {
    this.options.note(`desktop_sound_report ${position} ${delayMs} ms`);
  }

  async mute(isMuted: boolean): Promise<void> {
    this.options.note(`desktop_sound_mute ${isMuted}`);
    this.show(this.isAudible, isMuted);
  }

  /** The app in Linux sounds or not, and is muted or not. */
  show(isAudible: boolean, isMuted = false): void {
    this.isAudible = isAudible;
    this.isMuted = isMuted;
    const { platform, language, say } = this.options;
    const audible = isAudible && !isMuted;
    say({ type: 'sound', audible, muted: isMuted, language, platform });
  }

  startTone(): void {
    this.show(true, this.isMuted);
    const started = performance.now();
    setInterval(() => {
      const due = Math.floor((performance.now() - started) / CHUNK_MS);
      // A page that was asleep goes on from now.
      this.sent = Math.max(this.sent, due - 5);
      for (; this.sent < due; this.sent++) {
        if (!this.isMuted) this.onSound(tone(this.sent * CHUNK_FRAMES));
      }
    }, CHUNK_MS);
  }
}

function tone(position: number): ArrayBuffer {
  const samples = new Int16Array(2 * CHUNK_FRAMES);
  for (let index = 0; index < CHUNK_FRAMES; index++) {
    const turns = ((position + index) * PITCH) / SOUND_RATE;
    samples.fill(LOUDNESS * Math.sin(2 * Math.PI * turns), 2 * index, 2 * index + 2);
  }
  return encodeSound(position, samples);
}
