import { CHANNELS, type Pose } from '../layout/scene';
import { springAt } from './spring';

type Channel = (typeof CHANNELS)[number];

/** How close counts as there: under half a pixel, or a thousandth of a scale or an opacity. */
const REST: Record<Channel, number> = {
  x: 0.4,
  y: 0.4,
  scale: 0.001,
  opacity: 0.002,
  morph: 0.002,
  edge: 0.002,
  label: 0.002,
};
/** Past this, whatever is still moving is put where it is going. */
const LONGEST_MS = 1600;

interface Track {
  from: Pose;
  velocity: Pose;
  to: Pose;
  /** What painters read; updated in place every frame. */
  now: Pose;
  start: number;
  isMoving: boolean;
}

export interface Clock {
  now: () => number;
  request: (callback: (time: number) => void) => number;
  cancel: (handle: number) => void;
}

const browserClock: Clock = {
  now: () => performance.now(),
  request: (callback) => window.requestAnimationFrame(callback),
  cancel: (handle) => window.cancelAnimationFrame(handle),
};

const still = (): Pose => ({ x: 0, y: 0, scale: 0, opacity: 0, morph: 0, edge: 0, label: 0 });
const copy = (into: Pose, from: Pose) => {
  for (const channel of CHANNELS) into[channel] = from[channel];
};

export type Painter = (pose: Pose) => void;

/** What moved in a frame: `nodes` is false when only the view did. */
export interface FrameChange {
  nodes: boolean;
}

export type FrameListener = (change: FrameChange) => void;

const NODES_MOVED: FrameChange = { nodes: true };
const VIEW_MOVED: FrameChange = { nodes: false };

/**
 * Every moving thing on the map, eased by springs outside React: painters write the DOM
 * directly, and the frame loop runs only while something moves and someone can see it.
 */
export class MotionField {
  private readonly tracks = new Map<string, Track>();
  private readonly painters = new Map<string, Set<Painter>>();
  private readonly frameListeners = new Set<FrameListener>();
  private handle: number | null = null;
  private isUnseen = false;
  private isCalm = false;
  /** Frames drawn so far, for tests and for checking that the loop rests. */
  frames = 0;

  constructor(
    private readonly clock: Clock = browserClock,
    /** The key of the view: a frame where only it moves moves nothing on the map itself. */
    private readonly viewKey: string | null = null,
  ) {}

  pose(key: string): Pose | undefined {
    return this.tracks.get(key)?.now;
  }

  target(key: string): Pose | undefined {
    return this.tracks.get(key)?.to;
  }

  get isRunning(): boolean {
    return this.handle !== null;
  }

  /**
   * Eases each key to its pose. A key seen for the first time starts from `origin` (or where it
   * is going); keys left out are forgotten, except those `keep` holds on to.
   */
  setPoses(
    poses: ReadonlyMap<string, Pose>,
    options: {
      origin?: (key: string) => Pose | null;
      instant?: boolean;
      keep?: (key: string) => boolean;
    } = {},
  ): void {
    const time = this.clock.now();
    const instant = options.instant === true || this.isUnseen || this.isCalm;
    for (const key of [...this.tracks.keys()]) {
      if (!poses.has(key) && !options.keep?.(key)) this.tracks.delete(key);
    }
    for (const [key, to] of poses) this.aim(key, to, time, instant, options.origin?.(key) ?? null);
    this.paintAll(instant);
  }

  /** Moves one key at once, as the hand moves the view: no easing, nothing left moving. */
  jump(key: string, pose: Pose): void {
    this.aim(key, pose, this.clock.now(), true, null);
    const track = this.tracks.get(key);
    if (track) this.paintTrack(key, track);
    this.notifyFrame(this.changeOf(key));
  }

  /** Eases one key to a pose, leaving the others as they are; only it is painted. */
  ease(key: string, pose: Pose): void {
    const instant = this.isUnseen || this.isCalm;
    this.aim(key, pose, this.clock.now(), instant, null);
    const track = this.tracks.get(key);
    if (track) this.paintTrack(key, track);
    this.notifyFrame(this.changeOf(key));
    if (!instant && track?.isMoving) this.run();
  }

  /** Paints `key` now and on every frame it moves, until the returned function is called. */
  paint(key: string, painter: Painter): () => void {
    let set = this.painters.get(key);
    if (!set) {
      set = new Set();
      this.painters.set(key, set);
    }
    set.add(painter);
    const track = this.tracks.get(key);
    if (track) painter(track.now);
    return () => {
      set.delete(painter);
      if (set.size === 0) this.painters.delete(key);
    };
  }

  /** Called after every frame, and after every change made at once. */
  onFrame(listener: FrameListener): () => void {
    this.frameListeners.add(listener);
    return () => this.frameListeners.delete(listener);
  }

  /** Nobody is looking: everything goes where it is going, and the loop stops. */
  setUnseen(isUnseen: boolean): void {
    this.isUnseen = isUnseen;
    if (isUnseen) this.finish();
  }

  /** Reduced motion: changes land at once. */
  setCalm(isCalm: boolean): void {
    this.isCalm = isCalm;
    if (isCalm) this.finish();
  }

  finish(): void {
    for (const [key, track] of this.tracks) {
      if (!track.isMoving) continue;
      copy(track.now, track.to);
      track.isMoving = false;
      this.paintTrack(key, track);
    }
    this.stop();
    this.notifyFrame(NODES_MOVED);
  }

  /** The view went away: no frame is drawn for it any more. */
  halt(): void {
    this.stop();
  }

  private aim(key: string, to: Pose, time: number, instant: boolean, origin: Pose | null): void {
    const known = this.tracks.get(key);
    if (!known) {
      const from = origin && !instant ? { ...origin } : { ...to };
      this.tracks.set(key, {
        from,
        velocity: still(),
        to: { ...to },
        now: { ...from },
        start: time,
        isMoving: !instant && origin !== null,
      });
      return;
    }
    if (instant) {
      copy(known.to, to);
      copy(known.now, to);
      copy(known.from, to);
      known.velocity = still();
      known.isMoving = false;
      return;
    }
    const changed = CHANNELS.some((channel) => Math.abs(known.to[channel] - to[channel]) > 1e-9);
    if (!changed) return;
    // Picks up from where it is and how fast it goes, so a change mid-flight stays smooth.
    const seconds = (time - known.start) / 1000;
    for (const channel of CHANNELS) {
      const state = known.isMoving
        ? springAt(known.from[channel], known.velocity[channel], known.to[channel], seconds)
        : { value: known.now[channel], velocity: 0 };
      known.from[channel] = state.value;
      known.velocity[channel] = state.velocity;
    }
    copy(known.to, to);
    known.start = time;
    known.isMoving = true;
  }

  private paintAll(instant: boolean): void {
    for (const [key, track] of this.tracks) this.paintTrack(key, track);
    this.notifyFrame(NODES_MOVED);
    if (!instant && [...this.tracks.values()].some((track) => track.isMoving)) this.run();
  }

  private paintTrack(key: string, track: Track): void {
    const set = this.painters.get(key);
    if (set) for (const painter of set) painter(track.now);
  }

  private changeOf(key: string): FrameChange {
    return key === this.viewKey ? VIEW_MOVED : NODES_MOVED;
  }

  private notifyFrame(change: FrameChange): void {
    for (const listener of this.frameListeners) listener(change);
  }

  private run(): void {
    if (this.handle !== null || this.isUnseen) return;
    this.handle = this.clock.request(this.tick);
  }

  private stop(): void {
    if (this.handle !== null) this.clock.cancel(this.handle);
    this.handle = null;
  }

  private readonly tick = (): void => {
    this.handle = null;
    this.frames += 1;
    const time = this.clock.now();
    let isMoving = false;
    let change = VIEW_MOVED;
    for (const [key, track] of this.tracks) {
      if (!track.isMoving) continue;
      if (key !== this.viewKey) change = NODES_MOVED;
      const seconds = (time - track.start) / 1000;
      let isRest = time - track.start > LONGEST_MS;
      if (!isRest) {
        isRest = true;
        for (const channel of CHANNELS) {
          const state = springAt(
            track.from[channel],
            track.velocity[channel],
            track.to[channel],
            seconds,
          );
          track.now[channel] = state.value;
          if (
            Math.abs(state.value - track.to[channel]) > REST[channel] ||
            Math.abs(state.velocity) > REST[channel] * 10
          ) {
            isRest = false;
          }
        }
      }
      if (isRest) {
        copy(track.now, track.to);
        track.isMoving = false;
      } else isMoving = true;
      this.paintTrack(key, track);
    }
    this.notifyFrame(change);
    if (isMoving) this.run();
  };
}
