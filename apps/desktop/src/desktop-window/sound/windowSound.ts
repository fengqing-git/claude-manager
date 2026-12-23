import type { DesktopApp } from '@/ipc/types';
import type { FrameHeader, FrameRect, Platform, SoundMessage } from '../protocol';
import { inkOver } from './ink';
import { SoundButton, type SoundButtonOptions } from './soundButton';
import { SoundPlayer } from './soundPlayer';

/** The page's calls about sound. */
export interface SoundHost {
  /** This page can play sound from now on, which `onSound` gets as `readSound` reads it. */
  attach(onSound: (message: unknown) => void): Promise<void>;
  /** `position`: where the newest sound the page took in ends; `delayMs`: how late it is heard. */
  report(position: number, delayMs: number): Promise<void>;
  /** For all windows of the app, and for the next time it opens. */
  mute(isMuted: boolean): Promise<void>;
}

export interface WindowSoundOptions {
  host: SoundHost;
  platform: Platform;
  app: DesktopApp;
  button?: HTMLButtonElement;
  loadWords?: SoundButtonOptions['loadWords'];
  warn(reason: string, detail?: unknown): void;
}

/** The sound of the app in Linux, as far as this window has to do with it. */
export class WindowSound {
  private readonly player: SoundPlayer;
  private readonly button: SoundButton | null;
  private message: SoundMessage | null = null;

  constructor(private readonly options: WindowSoundOptions) {
    const { host, platform, app, button, loadWords, warn } = options;
    this.player = new SoundPlayer({
      report: (position, delayMs) => {
        host
          .report(position, delayMs)
          .catch((error: unknown) => warn('the shell refused a word about the sound', error));
      },
      warn,
    });
    this.button = button
      ? new SoundButton({ button, platform, app, loadWords, press: () => this.toggle() })
      : null;
    host
      .attach((sound) => this.player.play(sound))
      .catch((error: unknown) => warn('the shell has no sound for this window', error));
  }

  /** What the shell says of it: whether the app sounds, and whether it is muted. */
  show(message: SoundMessage): void {
    this.message = message;
    this.player.setMuted(message.muted);
    this.button?.show(message);
  }

  setTopInset(topInset: number): void {
    this.button?.setTopInset(topInset);
  }

  setFullscreen(isFullscreen: boolean): void {
    this.button?.setFullscreen(isFullscreen);
  }

  /** New pixels of the toplevel, which the button lies on. */
  see(frame: FrameHeader, rect: FrameRect, pixels: Uint8Array): void {
    if (!this.button) return;
    const ink = inkOver(frame, rect, pixels, this.button.span);
    if (ink) this.button.setInk(ink);
  }

  /** The button: at once here; the shell answers all windows. */
  private toggle(): void {
    const before = this.message;
    if (!before) return;
    const after = { ...before, muted: !before.muted, audible: false };
    this.show(after);
    this.options.host.mute(after.muted).catch((error: unknown) => {
      this.options.warn('the shell did not take the mute button', error);
      if (this.message === after) this.show(before);
    });
  }
}
