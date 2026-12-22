import { BUTTON, type InputMessage, LIMITS, type Platform } from './protocol';
import type { Hit } from './surfaces';

export interface PointerSink {
  input(event: InputMessage): void;
}

export interface PointerTarget {
  hit(x: number, y: number): Hit;
  /** The surface's size in logical pixels, for scrolling by pages. */
  height(id: number): number;
}

export interface PointerCapture {
  capture(pointerId: number): void;
  release(pointerId: number): void;
}

export type PointerLike = Pick<
  PointerEvent,
  | 'clientX'
  | 'clientY'
  | 'timeStamp'
  | 'buttons'
  | 'button'
  | 'ctrlKey'
  | 'metaKey'
  | 'isPrimary'
  | 'pointerId'
>;

/** Where and when the pointer was, in the window. */
export type PointLike = Pick<PointerEvent, 'clientX' | 'clientY' | 'timeStamp'>;

export type WheelLike = Pick<
  WheelEvent,
  'clientX' | 'clientY' | 'timeStamp' | 'deltaX' | 'deltaY' | 'deltaMode'
> & {
  /** Not standard, but WebKit and Chromium set them: 120 for each notch of a wheel. */
  wheelDeltaX?: number;
  wheelDeltaY?: number;
};

/** The `buttons` bit of each `button` number. */
const BUTTON_BITS = [1, 4, 2, 8, 16];

export type PointerPhase = 'down' | 'move' | 'up';

/**
 * The points a move really passed before its own, which the web view gathered into one event for
 * each frame. WebKit tells them from macOS 15.2 on.
 */
export function passedPoints(event: PointerEvent): PointLike[] {
  return event.getCoalescedEvents?.().slice(0, -1) ?? [];
}

interface Pressed {
  linux: number;
  /** Whether `buttons` has shown this button down: synthetic clicks leave it 0. */
  isTracked: boolean;
}

const LINUX_BUTTONS = [BUTTON.left, BUTTON.middle, BUTTON.right, BUTTON.back, BUTTON.forward];

/** Pixels in a line of a line-mode wheel: three lines a notch, as Windows scrolls 100. */
const LINE_PIXELS = 100 / 3;

/**
 * Pointer and wheel input for the window's surfaces. While a button is down, everything goes
 * to the surface it went down on, as Wayland's implicit grab does. Presses and releases come
 * from `button`; `buttons` catches up a release this window never heard of (a native window
 * drag swallows it), once `buttons` has shown that button down.
 */
export class Pointer {
  private hovered: number | null = null;
  private grab: Hit | null = null;
  /** Pressed buttons by `button` number. */
  private readonly pressed = new Map<number, Pressed>();
  private capturedId: number | null = null;

  constructor(
    private readonly platform: Platform,
    private readonly target: PointerTarget,
    private readonly sink: PointerSink,
    private readonly pointerCapture: PointerCapture,
    /** The window's title strip above the surfaces, in logical pixels: never Linux's. */
    private topInset = 0,
  ) {}

  /** The title strip came or went (a macOS window entering or leaving full screen). */
  setTopInset(topInset: number): void {
    this.topInset = topInset;
  }

  /** A pointerdown, pointermove or pointerup, and the points a move passed before its own. */
  update(event: PointerLike, phase: PointerPhase, passed: readonly PointLike[] = []): void {
    if (!event.isPrimary) return;
    for (const point of passed) this.reach(point);
    const surface = this.reach(event);
    if (!surface) return;
    for (const [button, entry] of this.pressed) {
      if (event.buttons & bitOf(button)) entry.isTracked = true;
    }
    // A move with a `button` is a second button going down or up during a press.
    const changed = phase !== 'move' || event.button >= 0 ? event.button : -1;
    if (changed >= 0) {
      const isDown =
        phase === 'down' || (phase === 'move' && (event.buttons & bitOf(changed)) !== 0);
      if (isDown) this.press(changed, event, surface);
      else this.release(changed, surface);
    }
    for (const [button, entry] of this.pressed) {
      if (entry.isTracked && !(event.buttons & bitOf(button))) this.release(button, surface);
    }
    if (this.pressed.size > 0) {
      if (this.capturedId === null) {
        this.capturedId = event.pointerId;
        this.pointerCapture.capture(event.pointerId);
      }
      return;
    }
    if (this.grab) {
      this.grab = null;
      this.releaseCapture();
      // The pointer may have been released over another surface, or over the title strip.
      const y = event.clientY - this.topInset;
      if (y < 0) {
        this.leave();
        return;
      }
      const under = this.focus(event.clientX, y);
      if (under.id !== surface.id) this.motion(under, event.clientX, y, event.timeStamp);
    }
  }

  /** Moves the pointer to a point; the surface that has it there, none over the title strip. */
  private reach(point: PointLike): Hit | null {
    const x = point.clientX;
    const y = point.clientY - this.topInset;
    if (y < 0 && !this.grab) {
      this.leave();
      return null;
    }
    const surface = this.focus(x, y);
    this.motion(surface, x, y, point.timeStamp);
    return surface;
  }

  private press(button: number, event: PointerLike, surface: Hit): void {
    // Pressed again without a release in between: that release was lost.
    if (this.pressed.has(button)) this.release(button, surface);
    const linux = this.linuxButton(button, event);
    this.pressed.set(button, { linux, isTracked: (event.buttons & bitOf(button)) !== 0 });
    this.grab ??= surface;
    this.sink.input({ type: 'pointer_button', id: this.grab.id, button: linux, pressed: true });
  }

  private release(button: number, surface: Hit): void {
    const entry = this.pressed.get(button);
    if (!entry) return;
    this.pressed.delete(button);
    this.sink.input({
      type: 'pointer_button',
      id: (this.grab ?? surface).id,
      button: entry.linux,
      pressed: false,
    });
  }

  /** The pointer left the window. */
  leave(): void {
    if (this.grab || this.hovered === null) return;
    this.sink.input({ type: 'pointer_leave', id: this.hovered });
    this.hovered = null;
  }

  /** The system took the pointer away (pointercancel, focus lost): every button goes up. */
  releaseAll(): void {
    for (const [button, { linux }] of this.pressed) {
      this.pressed.delete(button);
      const id = this.grab?.id ?? this.hovered;
      if (id === null) continue;
      this.sink.input({ type: 'pointer_button', id, button: linux, pressed: false });
    }
    this.grab = null;
    this.releaseCapture();
  }

  /** A surface went away. */
  forget(id: number): void {
    if (this.grab?.id === id) {
      this.pressed.clear();
      this.grab = null;
      this.releaseCapture();
    }
    if (this.hovered === id) this.hovered = null;
  }

  wheel(event: WheelLike): void {
    if (event.clientY < this.topInset && !this.grab) return;
    const surface = this.reach(event);
    if (!surface) return;
    let factor = 1;
    if (event.deltaMode === 1) factor = LINE_PIXELS;
    else if (event.deltaMode === 2) factor = this.target.height(surface.id);
    const dx = clamp(event.deltaX * factor, LIMITS.scroll);
    const dy = clamp(event.deltaY * factor, LIMITS.scroll);
    if (!Number.isFinite(dx) || !Number.isFinite(dy) || (dx === 0 && dy === 0)) return;
    const discrete = event.deltaMode !== 0 || (this.platform === 'windows' && isNotch(event));
    this.sink.input({ type: 'scroll', id: surface.id, dx, dy, discrete });
  }

  /** The surface under the pointer, or the grabbing one; leaving the one it was over. */
  private focus(x: number, y: number): Hit {
    if (this.grab) return this.grab;
    const surface = this.target.hit(x, y);
    if (this.hovered !== null && this.hovered !== surface.id) {
      this.sink.input({ type: 'pointer_leave', id: this.hovered });
    }
    this.hovered = surface.id;
    return surface;
  }

  /** `x`, `y` in the window below the title strip. */
  private motion(surface: Hit, x: number, y: number, time: number): void {
    const surfaceX = x - surface.originX;
    const surfaceY = y - surface.originY;
    if (!Number.isFinite(surfaceX) || !Number.isFinite(surfaceY)) return;
    this.sink.input({
      type: 'pointer_motion',
      id: surface.id,
      x: clamp(surfaceX, LIMITS.position),
      y: clamp(surfaceY, LIMITS.position),
      time,
    });
  }

  private linuxButton(button: number, event: PointerLike): number {
    // Control-click is a right click on a Mac.
    if (this.platform === 'macos' && button === 0 && event.ctrlKey && !event.metaKey) {
      return BUTTON.right;
    }
    return LINUX_BUTTONS[button] ?? BUTTON.left;
  }

  private releaseCapture(): void {
    if (this.capturedId === null) return;
    this.pointerCapture.release(this.capturedId);
    this.capturedId = null;
  }
}

/** Within ±`limit`, which the shell refuses beyond; NaN stays NaN. */
function clamp(value: number, limit: number): number {
  return Math.min(limit, Math.max(-limit, value));
}

function bitOf(button: number): number {
  return BUTTON_BITS[button] ?? 0;
}

/** A wheel's notch rather than a trackpad's pixels, as Windows reports it. */
function isNotch(event: WheelLike): boolean {
  const x = event.wheelDeltaX ?? 0;
  const y = event.wheelDeltaY ?? 0;
  return (x !== 0 || y !== 0) && x % 120 === 0 && y % 120 === 0;
}
