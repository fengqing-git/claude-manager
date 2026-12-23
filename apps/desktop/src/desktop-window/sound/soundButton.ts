import type { DesktopApp } from '@/ipc/types';
import type { PageLanguage, Platform, SoundMessage } from '../protocol';
import type { Ink, Span } from './ink';
import { loadSoundWords, type SoundWords } from './soundWords';

/** Along the window's upper edge; the look is in `soundButton.css`. */
const PLACES: Record<Platform, Span> = {
  /** The right end of the strip, as far from the edge as the traffic lights at the left one. */
  macos: { right: 9, width: 28 },
  /** Left of the three window buttons Linux draws, where tabs leave some room to drag by. */
  windows: { right: 116, width: 28 },
};
/** Where it comes and goes with the sound, it stays this much longer. */
const LINGER_MS = 2_500;

export interface SoundButtonOptions {
  button: HTMLButtonElement;
  platform: Platform;
  /** Google Chrome's window always has one, Claude's once it sounded. */
  app: DesktopApp;
  press(): void;
  /** Loads the words; by default one language's own chunk. */
  loadWords?: (language: PageLanguage) => Promise<SoundWords>;
}

/**
 * Shows whether Linux's sound is heard, and mutes it. On macOS it stands in the strip above
 * Linux's window, also over the app's bar, which leaves it the room. On Windows there is no
 * strip: while something sounds, and while it is muted, it lies in the title row Linux draws.
 */
export class SoundButton {
  readonly span: Span;
  private message: SoundMessage | null = null;
  private hasSounded = false;
  private isLingering = false;
  private lingerTimer: ReturnType<typeof setTimeout> | undefined;
  private topInset = 0;
  private isFullscreen = false;
  private words: SoundWords | null = null;
  private language: PageLanguage | null = null;

  constructor(private readonly options: SoundButtonOptions) {
    const { button, platform, press } = options;
    this.span = PLACES[platform];
    button.dataset.platform = platform;
    button.style.right = `${this.span.right}px`;
    button.style.width = `${this.span.width}px`;
    // The keyboard stays with Linux.
    button.addEventListener('mousedown', (event) => event.preventDefault());
    button.addEventListener('click', press);
  }

  show(message: SoundMessage): void {
    if (hasNews(this.message) && !hasNews(message)) this.linger();
    this.message = message;
    this.hasSounded ||= message.audible;
    this.speak(message.language);
    this.update();
  }

  /** The strip above Linux's window came, went or changed its height. */
  setTopInset(topInset: number): void {
    this.topInset = topInset;
    this.update();
  }

  /**
   * In full screen Linux draws no title row, and what it shows there is not to be covered. Only
   * the shell can tell: a maximized window is as large where the taskbar hides itself.
   */
  setFullscreen(isFullscreen: boolean): void {
    this.isFullscreen = isFullscreen;
    this.update();
  }

  /** What stands out from the pixels it lies on. */
  setInk(ink: Ink): void {
    const { dataset } = this.options.button;
    if (dataset.ink !== ink) dataset.ink = ink;
  }

  private update(): void {
    const { message, words } = this;
    if (!message) return;
    const { button } = this.options;
    const { muted, audible } = message;
    button.dataset.sound = muted ? 'off' : audible ? 'on' : 'none';
    button.setAttribute('aria-pressed', String(muted));
    if (words) {
      button.setAttribute('aria-label', words.mute);
      button.title = muted ? words.unmute : words.mute;
    }
    button.hidden = !this.isShown(message);
  }

  private isShown(message: SoundMessage): boolean {
    const { platform, app } = this.options;
    if (platform === 'windows') {
      return (hasNews(message) || this.isLingering) && !this.isFullscreen;
    }
    return this.topInset > 0 && (app === 'chrome' || this.hasSounded || message.muted);
  }

  private linger(): void {
    this.isLingering = true;
    clearTimeout(this.lingerTimer);
    this.lingerTimer = setTimeout(() => {
      // Never from under the pointer: the click would go to Linux instead.
      if (this.options.button.matches(':hover')) {
        this.linger();
        return;
      }
      this.isLingering = false;
      this.update();
    }, LINGER_MS);
  }

  private speak(language: PageLanguage): void {
    if (language === this.language) return;
    this.language = language;
    (this.options.loadWords ?? loadSoundWords)(language).then(
      (words) => {
        if (this.language !== language) return;
        this.words = words;
        this.update();
      },
      (error: unknown) => {
        // Asked for again with the next message.
        this.language = null;
        console.error("desktop window: the sound button's words did not load", error);
      },
    );
  }
}

/** Something to show where the button is not always there. */
function hasNews(message: SoundMessage | null): boolean {
  return message !== null && (message.audible || message.muted);
}
