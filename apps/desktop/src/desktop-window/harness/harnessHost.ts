import { SAMPLE_PEER, sampleGrantPlugin } from '@/ipc/mock/grantSamples';
import type { DesktopApp } from '@/ipc/types';
import type { DesktopHost } from '../host';
import type { Attached, InputMessage, PageLanguage, Platform, WindowCommand } from '../protocol';
import { FakePickerHost } from './fakePicker';
import { FakeSoundHost } from './fakeSound';
import { cropPixels, encodeFrame, type RectPixels } from './frameEncoder';
import { bufferSide, fill, paintPopup, paintWindow, screenScale } from './syntheticScreen';

export const TOPLEVEL = 1;
export const POPUP = 2;
const POPUP_RECT = { x: 160, y: 96, width: 280, height: 200 };
const CARET = { x: 620, y: 432, width: 2, height: 20 };
/** F8 in Linux: the harness's Claude asks for a folder, as a click on "Open folder" would. */
const PICKER_KEY = 66;
/** The strip's height with the app's bar, as the shell makes it. */
const BAR_HEIGHT = { macos: 28, windows: 32 } as const;

type Logged = { at: number; what: string };

/**
 * Stands in for the shell and Linux: a toplevel at the window's size, a menu that a click
 * closes, a text field's caret that blinks. Like Linux it sends a window's next frame only
 * after the last one was acknowledged.
 */
export class HarnessHost implements DesktopHost {
  readonly log: Logged[] = [];
  readonly stats = { framesSent: 0, framesAcknowledged: 0, inputCalls: 0, inputEvents: 0 };
  onLog: (entry: Logged) => void = () => {};
  private send: (message: unknown) => void = () => {};
  private readonly inFlight = new Map<number, number>();
  private readonly waiting = new Map<number, () => ArrayBuffer>();
  private serial = 0;
  private scale = 1;
  private size = { width: 0, height: 0 };
  private screen: Uint8Array = new Uint8Array(0);
  private caretOn = false;
  private isPopupOpen = false;
  private hasSentCaret = false;
  private pickerRequest = 0;
  private topInset: number;
  readonly picker: FakePickerHost;
  readonly sound: FakeSoundHost;

  constructor(
    private readonly platform: Platform,
    /** Without the stream the page shows only what a check sends it. */
    private readonly options: {
      stream: boolean;
      topInset: number;
      cornerRadius: number;
      /** Like Linux today: the caret's rectangle only once a composition began. */
      isCaretLate: boolean;
      language?: PageLanguage;
      isFullscreen?: boolean;
      app?: DesktopApp;
    },
  ) {
    this.topInset = options.topInset;
    this.picker = new FakePickerHost(platform, {
      closed: (request) => this.send({ type: 'picker_closed', request }),
      note: (what) => this.note(what),
    });
    this.sound = new FakeSoundHost({
      platform,
      language: options.language ?? 'zh-TW',
      say: (message) => this.send(message),
      note: (what) => this.note(what),
    });
  }

  /** Claude Desktop asks for folders: the shell's `picker` message. */
  openPicker(multiple = false): number {
    const request = ++this.pickerRequest;
    this.send({
      type: 'picker',
      request,
      title: multiple ? 'Select folders to add to this project' : 'Select a folder for Claude Code',
      acceptLabel: 'Select',
      multiple,
      language: this.options.language ?? 'zh-TW',
      platform: this.platform,
    });
    return request;
  }

  /** Linux withdrew its chooser. */
  withdrawPicker(): void {
    this.send({ type: 'picker_closed', request: this.pickerRequest });
  }

  /** In a linked window the strip says whose computer it is. */
  showLinked(label: string): void {
    const { platform } = this;
    this.setInset(BAR_HEIGHT[platform]);
    this.send({ type: 'linked', label, language: this.options.language ?? 'zh-TW', platform });
  }

  /** Someone else operates this computer: the strip holds the app's bar. */
  startSession(connected: boolean): void {
    const ago = (seconds: number) => new Date(Date.now() - seconds * 1000).toISOString();
    this.setInset(BAR_HEIGHT[this.platform]);
    this.sendSession({
      id: 'grant-1',
      ...sampleGrantPlugin(this.options.language ?? 'zh-TW'),
      ...SAMPLE_PEER,
      connected,
      requestedAt: ago(783),
      startedAt: ago(754),
    });
  }

  endSession(grant: string): Promise<void> {
    this.note(`desktop_end_grant ${grant}`);
    this.sendSession(null);
    this.setInset(this.options.topInset);
    return Promise.resolve();
  }

  private sendSession(grant: unknown): void {
    const { platform } = this;
    this.send({ type: 'session', grant, language: this.options.language ?? 'zh-TW', platform });
  }

  private setInset(topInset: number): void {
    this.topInset = topInset;
    const isFullscreen = this.options.isFullscreen === true;
    const hasButtons = this.platform === 'macos' && !isFullscreen && topInset > 0;
    this.send({ type: 'inset', topInset, hasButtons, isFullscreen });
    this.resize();
  }

  attach(onMessage: (message: unknown) => void): Promise<Attached> {
    this.send = onMessage;
    setTimeout(() => this.boot(), 0);
    return Promise.resolve({
      platform: this.platform,
      window: TOPLEVEL,
      app: this.options.app ?? 'claude',
      topInset: this.topInset,
    });
  }

  frameDone(id: number, serial: number): Promise<void> {
    if (this.inFlight.get(id) !== serial) this.note(`unexpected frame_done ${id}/${serial}`);
    this.inFlight.delete(id);
    this.stats.framesAcknowledged++;
    const next = this.waiting.get(id);
    if (next) {
      this.waiting.delete(id);
      this.post(id, next);
    }
    return Promise.resolve();
  }

  input(events: InputMessage[]): Promise<void> {
    this.stats.inputCalls++;
    this.stats.inputEvents += events.length;
    for (const event of events) {
      if (event.type === 'preedit' && this.options.isCaretLate && !this.hasSentCaret) {
        this.hasSentCaret = true;
        this.send({ type: 'text_input', id: TOPLEVEL, active: true, ...CARET });
      }
      if (event.type !== 'pointer_motion') this.note(JSON.stringify(event));
      if (event.type === 'key' && event.pressed && event.code === PICKER_KEY) this.openPicker();
      const isPress = event.type === 'pointer_button' && event.pressed;
      // A click on the menu or Escape closes it; a right click opens it again.
      if ((isPress && event.id === POPUP) || (event.type === 'key' && event.code === 1)) {
        this.closePopup();
      } else if (isPress && event.button === 273) {
        this.openPopup();
      }
    }
    return Promise.resolve();
  }

  paste(): Promise<void> {
    this.note('desktop_paste');
    return Promise.resolve();
  }

  windowCommand(command: WindowCommand): Promise<void> {
    this.note(`desktop_window_command ${command}`);
    return Promise.resolve();
  }

  title(): Promise<string | null> {
    return Promise.resolve('Claude');
  }

  /** Sends a frame for `id` now, or once its last frame is acknowledged; the latest wins. */
  post(id: number, frame: () => ArrayBuffer): void {
    if (this.inFlight.has(id)) {
      this.waiting.set(id, frame);
      return;
    }
    const buffer = frame();
    const headerLength = new DataView(buffer).getUint32(0, true);
    const header = JSON.parse(new TextDecoder().decode(new Uint8Array(buffer, 4, headerLength)));
    this.inFlight.set(id, header.serial);
    this.stats.framesSent++;
    this.send(buffer);
  }

  nextSerial(): number {
    return ++this.serial;
  }

  /** Sends a message as the shell would. */
  emit(message: unknown): void {
    this.send(message);
  }

  private boot(): void {
    if (!this.options.stream) return;
    this.scale = screenScale();
    this.send({ type: 'cursor', shape: 'default' });
    this.resize();
    window.addEventListener('resize', () => this.resize());
    setTimeout(() => this.openPopup(), 300);
    const caret = this.options.isCaretLate ? { x: 0, y: 0, width: 0, height: 0 } : CARET;
    this.send({ type: 'text_input', id: TOPLEVEL, active: true, ...caret });
    setInterval(() => this.blink(), 530);
  }

  private resize(): void {
    const width = Math.max(1, window.innerWidth);
    const height = Math.max(1, window.innerHeight - this.topInset);
    if (width === this.size.width && height === this.size.height) return;
    this.size = { width, height };
    this.send({
      type: 'surface',
      id: TOPLEVEL,
      role: 'toplevel',
      parent: null,
      x: 0,
      y: 0,
      width,
      height,
    });
    this.post(TOPLEVEL, () => {
      this.screen = paintWindow(width, height, this.scale, 1, this.options.cornerRadius);
      const bufferWidth = bufferSide(width, this.scale);
      const bufferHeight = bufferSide(height, this.scale);
      return this.frame(TOPLEVEL, bufferWidth, bufferHeight, [
        { x: 0, y: 0, width: bufferWidth, height: bufferHeight, pixels: this.screen },
      ]);
    });
  }

  private blink(): void {
    this.caretOn = !this.caretOn;
    const { scale } = this;
    const rect = {
      x: Math.round(CARET.x * scale),
      y: Math.round(CARET.y * scale),
      width: bufferSide(CARET.width, scale),
      height: bufferSide(CARET.height, scale),
    };
    const bufferWidth = bufferSide(this.size.width, scale);
    const bufferHeight = bufferSide(this.size.height, scale);
    if (rect.x + rect.width > bufferWidth || rect.y + rect.height > bufferHeight) return;
    this.post(TOPLEVEL, () => {
      const color = this.caretOn
        ? { blue: 0x20, green: 0x20, red: 0x20, alpha: 255 }
        : { blue: 0xf0, green: 0xf5, red: 0xf9, alpha: 255 };
      fill(this.screen, bufferWidth, rect, color);
      return this.frame(TOPLEVEL, bufferWidth, bufferHeight, [
        { ...rect, pixels: cropPixels(this.screen, bufferWidth, rect) },
      ]);
    });
  }

  private openPopup(): void {
    if (this.isPopupOpen) return;
    this.isPopupOpen = true;
    this.send({ type: 'surface', id: POPUP, role: 'popup', parent: TOPLEVEL, ...POPUP_RECT });
    this.post(POPUP, () => {
      const { scale } = this;
      const width = bufferSide(POPUP_RECT.width, scale);
      const height = bufferSide(POPUP_RECT.height, scale);
      const pixels = paintPopup(POPUP_RECT.width, POPUP_RECT.height, scale);
      return this.frame(POPUP, width, height, [{ x: 0, y: 0, width, height, pixels }]);
    });
  }

  private closePopup(): void {
    if (!this.isPopupOpen) return;
    this.isPopupOpen = false;
    this.inFlight.delete(POPUP);
    this.waiting.delete(POPUP);
    this.send({ type: 'closed', id: POPUP });
  }

  private frame(id: number, width: number, height: number, rects: RectPixels[]): ArrayBuffer {
    return encodeFrame({ id, serial: this.nextSerial(), scale: this.scale, width, height }, rects);
  }

  private note(what: string): void {
    const entry = { at: Math.round(performance.now()), what };
    this.log.push(entry);
    if (this.log.length > 200) this.log.shift();
    this.onLog(entry);
  }
}
