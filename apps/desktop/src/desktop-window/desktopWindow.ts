import { FrameClock } from './frameClock';
import { FrameReceiver } from './frames';
import { type DesktopHost, isFrameBuffer } from './host';
import { Keyboard } from './keyboard';
import { Outbox } from './outbox';
import { Painter } from './painter';
import { type MountPicker, PickerSlot } from './picker/pickerSlot';
import { Pointer, type PointerPhase, passedPoints } from './pointer';
import { type Attached, type InputMessage, parseControlMessage } from './protocol';
import type { Layer, Renderer, RendererKind } from './renderer';
import { createRenderer } from './renderers';
import { type MountSession, SessionSlot } from './session/sessionSlot';
import { WindowSound } from './sound/windowSound';
import { Surfaces } from './surfaces';
import { TextInput } from './textInput';

/** Messages that arrive before the shell answers the attach wait, at most this many. */
const EARLY_LIMIT = 512;
/** What the traffic lights take of a macOS title bar's left end, in logical pixels. */
const BUTTONS_WIDTH = 78;

export interface DesktopWindowOptions {
  host: DesktopHost;
  canvas: HTMLCanvasElement;
  field: HTMLTextAreaElement;
  /** The window's title strip: a drag region over the top inset. */
  titleBar?: HTMLElement;
  /**
   * Over the strip and the canvas: the app's bar, while someone else operates this computer or,
   * in a linked window, for good.
   */
  session?: HTMLElement;
  /** Mutes Linux's sound; without it sound is played all the same. */
  mute?: HTMLButtonElement;
  prefer?: RendererKind;
  /** Loads the folder picker; by default its own chunk, on the first picker. */
  loadPicker?: () => Promise<MountPicker>;
  /** Loads the bar; by default its own chunk, once it has something to say. */
  loadSession?: () => Promise<MountSession>;
}

/** Attaches to the shell and runs the window until the page goes away. */
export async function startDesktopWindow(options: DesktopWindowOptions): Promise<DesktopWindow> {
  const early: unknown[] = [];
  let desktop: DesktopWindow | null = null;
  const attached = await options.host.attach((message) => {
    if (desktop) desktop.handle(message);
    // A frame is copied: the host may take its buffer back once this returns.
    else if (early.length < EARLY_LIMIT)
      early.push(isFrameBuffer(message) ? message.slice(0) : message);
  });
  const renderer = createRenderer(options.canvas, options.prefer) ?? blindRenderer();
  desktop = new DesktopWindow(attached, options, renderer);
  for (const message of early.splice(0)) desktop.handle(message);
  return desktop;
}

export class DesktopWindow {
  readonly surfaces: Surfaces;
  readonly painter: Painter;
  private readonly frames: FrameReceiver;
  private readonly clock: FrameClock;
  private readonly keyboard: Keyboard;
  private readonly pointer: Pointer;
  private readonly text: TextInput;
  private readonly canvas: HTMLCanvasElement;
  private readonly field: HTMLTextAreaElement;
  private readonly titleBar: HTMLElement | undefined;
  /** The strip's height in logical pixels; it changes with full screen and with the bar. */
  private inset: number;
  /** Whether the traffic lights lie in it. */
  private hasButtons: boolean;
  /** Claude's folder chooser, drawn over the window; while it is open Linux gets no input. */
  private readonly picker: PickerSlot;
  private readonly session: SessionSlot | null;
  private readonly sound: WindowSound;
  private readonly warned = new Set<string>();

  constructor(
    readonly attached: Attached,
    options: DesktopWindowOptions,
    readonly renderer: Renderer,
  ) {
    const { host, canvas, field, titleBar, loadPicker, session, loadSession, mute } = options;
    this.canvas = canvas;
    this.field = field;
    this.titleBar = titleBar;
    const { platform } = attached;
    this.inset = attached.topInset;
    this.hasButtons = platform === 'macos' && this.inset > 0;
    const surfaces = new Surfaces(attached.window);
    this.surfaces = surfaces;
    const outbox = new Outbox(host);
    // While the picker is open only releases reach Linux, so nothing stays held behind it.
    const sink = {
      input: (event: InputMessage) => {
        if (!this.picker.isOpen || isRelease(event)) outbox.input(event);
      },
    };
    this.picker = new PickerSlot({
      host: host.picker,
      onOpen: () => this.pickerOpened(),
      onGone: () => this.focusInput(),
      load: loadPicker,
    });
    this.session = session
      ? new SessionSlot({
          strip: session,
          end: (grant) => host.endSession(grant),
          load: loadSession,
        })
      : null;
    this.sound = new WindowSound({
      host: host.sound,
      platform,
      app: attached.app,
      button: mute,
      warn: (reason, detail) => this.warn(reason, detail),
    });

    this.text = new TextInput(field, sink, (id) => {
      const surface = surfaces.get(id);
      if (!surface) return null;
      const origin = surfaces.origin(surface);
      return { x: origin.x, y: origin.y + this.inset };
    });
    this.keyboard = new Keyboard(
      platform,
      {
        ...sink,
        paste: (isPlain) => {
          if (!this.picker.isOpen) outbox.paste(isPlain);
        },
        command: (command) => outbox.command(command),
      },
      () => this.text.isActive,
      attached.app,
    );
    this.pointer = new Pointer(
      platform,
      {
        hit: (x, y) => surfaces.hit(x, y),
        height: (id) => surfaces.get(id)?.geometry?.height || window.innerHeight,
      },
      sink,
      {
        capture: (pointerId) => canvas.setPointerCapture(pointerId),
        release: (pointerId) => {
          if (canvas.hasPointerCapture(pointerId)) canvas.releasePointerCapture(pointerId);
        },
      },
      this.inset,
    );
    const clock = new FrameClock();
    this.clock = clock;
    this.painter = new Painter(
      canvas,
      renderer,
      () => this.layers(),
      () => clock.drew(),
    );
    this.frames = new FrameReceiver({
      surfaces,
      renderer,
      acknowledge: (id, serial, timing) => {
        host
          .frameDone(id, serial, timing)
          .catch((error: unknown) => this.warn('the shell refused an acknowledgement', error));
      },
      onPixels: () => this.painter.request(),
      onFirstRow: (frame, rect, pixels) => {
        if (frame.id === attached.window) this.sound.see(frame, rect, pixels);
      },
      clock,
    });
    this.showTitleBar();
    this.listen();
    this.focusInput();
  }

  get topInset(): number {
    return this.inset;
  }

  handle(message: unknown): void {
    if (isFrameBuffer(message)) {
      this.frames.receive(message);
      return;
    }
    const control = parseControlMessage(message);
    if (!control) {
      this.warn('a message this page does not know', message);
      return;
    }
    switch (control.type) {
      case 'surface':
        if (!this.surfaces.apply(control)) this.warn('a surface too many');
        this.text.place();
        this.painter.request();
        break;
      case 'closed':
        this.surfaces.remove(control.id);
        this.renderer.remove(control.id);
        this.clock.forget(control.id);
        this.pointer.forget(control.id);
        this.text.forget(control.id);
        this.focusInput();
        this.painter.request();
        break;
      case 'cursor':
        this.canvas.style.cursor = control.shape;
        break;
      case 'text_input':
        this.text.update(control);
        this.focusInput();
        break;
      case 'focus':
        if (control.focused) this.focusInput(true);
        else this.releaseAll();
        break;
      case 'inset':
        this.inset = control.topInset;
        this.hasButtons = control.hasButtons;
        this.pointer.setTopInset(control.topInset);
        this.sound.setFullscreen(control.isFullscreen);
        this.showTitleBar();
        this.text.place();
        this.painter.request();
        break;
      case 'session':
      case 'linked':
        this.session?.show(control);
        break;
      case 'sound':
        this.sound.show(control);
        break;
      case 'picker':
        this.picker.open(control);
        break;
      case 'picker_closed':
        this.picker.closed(control.request);
        break;
    }
  }

  /** Whether a folder picker covers the window. */
  get isPickerOpen(): boolean {
    return this.picker.isOpen;
  }

  private showTitleBar(): void {
    // The picker hangs below the strip, which stays the window's drag region.
    const { style } = document.documentElement;
    style.setProperty('--desktop-top-inset', `${this.inset}px`);
    style.setProperty('--window-buttons', this.hasButtons ? `${BUTTONS_WIDTH}px` : '0px');
    this.sound.setTopInset(this.inset);
    if (!this.titleBar) return;
    this.titleBar.style.height = `${this.inset}px`;
    this.titleBar.hidden = this.inset === 0;
  }

  /** Lets go of everything Linux holds; the sheet takes the focus once it is drawn. */
  private pickerOpened(): void {
    this.releaseAll();
    this.pointer.leave();
  }

  /**
   * Surfaces below the title strip, which repeats the toplevel's first row of pixels, over a
   * backdrop of the toplevel's edge colour; nothing until the toplevel has pixels.
   */
  private layers(): Layer[] {
    const inset = this.inset;
    const visible = this.surfaces.visible();
    const layers: Layer[] = visible.map((surface) => {
      const origin = this.surfaces.origin(surface);
      return {
        id: surface.id,
        x: origin.x,
        y: origin.y + inset,
        scale: surface.buffer?.scale ?? 1,
      };
    });
    const toplevel = visible.find((surface) => surface.role === 'toplevel');
    if (!toplevel?.buffer) return layers;
    const { id, buffer } = toplevel;
    const backdrop: Layer = { id, x: 0, y: 0, scale: buffer.scale, backdrop: true };
    if (inset === 0) return [backdrop, ...layers];
    return [backdrop, { id, x: 0, y: 0, scale: buffer.scale, band: inset }, ...layers];
  }

  /**
   * Keys go to the hidden text field while Linux has a text field, else to the canvas; while
   * the picker is open they stay in the picker.
   */
  private focusInput(force = false): void {
    if (this.picker.isShown) return;
    if (!force && !document.hasFocus()) return;
    const target = this.text.isActive ? this.field : this.canvas;
    if (document.activeElement !== target) target.focus({ preventScroll: true });
  }

  private releaseAll(): void {
    this.keyboard.releaseAll();
    this.pointer.releaseAll();
  }

  private listen(): void {
    const { canvas } = this;
    window.addEventListener(
      'keydown',
      (event) => {
        if (this.picker.isOpen) this.keyboard.windowShortcut(event);
        else this.keyboard.keydown(event);
      },
      true,
    );
    window.addEventListener(
      'keyup',
      (event) => {
        if (!this.picker.isOpen) this.keyboard.keyup(event);
      },
      true,
    );
    window.addEventListener('blur', () => this.releaseAll());
    window.addEventListener('focus', () => this.focusInput());
    document.addEventListener('visibilitychange', () => {
      if (document.hidden) this.releaseAll();
    });
    // Keep the keyboard on the field or the canvas while the window is in front.
    document.addEventListener('focusout', () => setTimeout(() => this.focusInput(), 0));

    const onPointer = (phase: PointerPhase) => (event: PointerEvent) => {
      if (this.picker.isOpen) return;
      event.preventDefault();
      if (phase === 'down') {
        this.text.pressedAt(event.clientX, event.clientY);
        this.focusInput(true);
      }
      this.pointer.update(event, phase, phase === 'move' ? passedPoints(event) : []);
    };
    canvas.addEventListener('pointerdown', onPointer('down'));
    canvas.addEventListener('pointermove', onPointer('move'));
    canvas.addEventListener('pointerup', onPointer('up'));
    canvas.addEventListener('pointercancel', () => this.pointer.releaseAll());
    canvas.addEventListener('pointerleave', () => this.pointer.leave());
    canvas.addEventListener(
      'wheel',
      (event) => {
        if (this.picker.isOpen) return;
        event.preventDefault();
        this.pointer.wheel(event as WheelEvent & { wheelDeltaX?: number; wheelDeltaY?: number });
      },
      { passive: false },
    );
    // The Edit menu's Paste (⌘V itself is a key the keyboard prevents, so it never gets here);
    // in the picker it pastes into the picker's own field.
    document.addEventListener('paste', (event) => {
      if (this.picker.isOpen) return;
      event.preventDefault();
      this.keyboard.paste();
    });
    // The picker's text fields keep their selection and their Cut, Copy and Paste menu.
    document.addEventListener('selectstart', (event) => {
      if (!this.picker.isOpen) event.preventDefault();
    });
    document.addEventListener('contextmenu', (event) => {
      if (!this.picker.isOpen || !isPickerField(event.target, this.field)) event.preventDefault();
    });
    for (const type of ['dragstart', 'gesturestart', 'gesturechange']) {
      document.addEventListener(type, (event) => event.preventDefault());
    }
  }

  private warn(reason: string, detail?: unknown): void {
    if (this.warned.has(reason)) return;
    this.warned.add(reason);
    console.warn(`desktop window: ${reason}`, detail ?? '');
  }
}

/** Input that lets go of something: Linux never keeps a key or button held behind a dialog. */
function isRelease(event: InputMessage): boolean {
  switch (event.type) {
    case 'key':
    case 'pointer_button':
      return !event.pressed;
    case 'pointer_leave':
      return true;
    case 'preedit':
      return event.text === '';
    default:
      return false;
  }
}

/** A text field of the picker's own, not the hidden one that types into Linux. */
function isPickerField(target: EventTarget | null, field: HTMLTextAreaElement): boolean {
  return (
    target !== field &&
    (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement)
  );
}

/** Without any canvas context frames are still acknowledged, so Linux is never left waiting. */
function blindRenderer(): Renderer {
  console.error('desktop window: the webview offers neither WebGL nor a 2D canvas');
  return {
    kind: '2d',
    maxSide: 0,
    resize: () => false,
    upload: () => {},
    remove: () => {},
    draw: () => {},
  };
}
