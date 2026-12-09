import type { Layer, Renderer } from './renderer';

/** How long a draw waits for an animation frame that may never come (an occluded window). */
const FALLBACK_MS = 100;

/**
 * Keeps the canvas at the window's size in device pixels and draws on the next animation
 * frame, or at once while the page is hidden, where animation frames stop.
 */
export class Painter {
  private isScheduled = false;
  private animationFrame = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private ratio = window.devicePixelRatio || 1;
  /** The observer's last size in device pixels, and the CSS size and ratio it measured. */
  private measured:
    | { device: ResizeObserverSize; cssWidth: number; cssHeight: number; ratio: number }
    | undefined;

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly renderer: Pick<Renderer, 'draw'>,
    private readonly layers: () => Layer[],
    private readonly onDraw?: () => void,
  ) {
    const observer = new ResizeObserver(([entry]) => {
      if (!entry) return;
      const device = entry.devicePixelContentBoxSize?.[0];
      this.resize(entry.contentRect.width, entry.contentRect.height, device);
    });
    try {
      observer.observe(canvas, { box: 'device-pixel-content-box' });
    } catch {
      observer.observe(canvas);
    }
    this.watchRatio();
    // The observer reports only at the next rendering update; a first frame may come sooner.
    const { width, height } = canvas.getBoundingClientRect();
    this.resize(width, height);
  }

  request(): void {
    if (document.hidden) {
      this.draw();
      return;
    }
    if (this.isScheduled) return;
    this.isScheduled = true;
    this.animationFrame = requestAnimationFrame(this.run);
    this.timer = setTimeout(this.run, FALLBACK_MS);
  }

  draw(): void {
    this.renderer.draw(this.layers(), this.ratio);
    this.onDraw?.();
  }

  private readonly run = (): void => {
    if (!this.isScheduled) return;
    this.isScheduled = false;
    cancelAnimationFrame(this.animationFrame);
    clearTimeout(this.timer);
    this.draw();
  };

  private resize(cssWidth: number, cssHeight: number, device?: ResizeObserverSize): void {
    const ratio = window.devicePixelRatio || 1;
    if (device) this.measured = { device, cssWidth, cssHeight, ratio };
    const width = Math.max(1, device ? device.inlineSize : Math.round(cssWidth * ratio));
    const height = Math.max(1, device ? device.blockSize : Math.round(cssHeight * ratio));
    this.ratio = cssWidth > 0 ? width / cssWidth : ratio;
    if (this.canvas.width !== width || this.canvas.height !== height) {
      this.canvas.width = width;
      this.canvas.height = height;
    }
    // Resizing clears the canvas; drawing now leaves no blank frame.
    this.draw();
  }

  /** A move to a screen of another scale changes the ratio without changing the CSS size. */
  private watchRatio(): void {
    const query = window.matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`);
    query.addEventListener(
      'change',
      () => {
        const { width, height } = this.canvas.getBoundingClientRect();
        // The observer may have measured the new scale first: its device pixels stay.
        const measured = this.measured;
        const device =
          measured &&
          measured.ratio === (window.devicePixelRatio || 1) &&
          measured.cssWidth === width &&
          measured.cssHeight === height
            ? measured.device
            : undefined;
        this.resize(width, height, device);
        this.watchRatio();
      },
      { once: true },
    );
  }
}
