import { SOUND_RATE } from './soundChunk';
import { FIRST_LEAD } from './soundMessages';

const frames = (milliseconds: number) => (SOUND_RATE / 1000) * milliseconds;

const MAX_LEAD = frames(200);
/** Sound this much earlier than wanted has piled up: the oldest is skipped. */
const MAX_EXCESS = frames(100);
/** What comes this soon after a skip had piled up as well. */
const SAME_PILE = frames(20);
/** Sound at most this late is still played, later, and the lead grows by as much and a margin. */
const MAX_SHIFT = frames(40);
const MARGIN = frames(15);
/** Sound later than that is left out, and the lead grows by this. */
const GROWTH = frames(20);
/** Late for this long without a break: the way here has become longer, so it starts anew. */
const LATE_PATIENCE = frames(60);
/** After a pause this long it starts anew too, and when Linux's clock jumped. */
const LONG_GAP = frames(500);
/** Sound rises from silence and falls to it over this long, so that no edge clicks. */
const FADE = frames(3);
const STEP = 1 / FADE;
/** After this much sound, none of it late, a longer lead shrinks by a step. */
const CALM = frames(10_000);
const RELAX_STEP = frames(10);
/** Further than this from the wanted lead, playing bends until it is this near again. */
const DEAD_BAND = frames(8);
const SETTLED = frames(2);
/** The most playing bends, half a per cent, which nobody hears: 40 ms off or more. */
const MAX_BEND = 0.005;
const BEND_PER_FRAME = MAX_BEND / frames(40);
/** How much sound the average lead covers, about. */
const AVERAGED = frames(1_280);
/** 1.4 seconds, more than all of the above together. */
const CAPACITY = 1 << 16;

/**
 * Linux's sound between its arrival and the loudspeaker. Each chunk has its place on Linux's
 * clock, so silence, which is never sent, lasts as long here as there, and sound that comes too
 * late is late once instead of delaying all that follows. Two clocks are never quite equally
 * fast: the difference is taken up by playing a trace faster or slower, and as long as there is
 * none every sample leaves as it came.
 *
 * `push` and `pull` run in the audio thread and allocate nothing.
 */
export class SoundBuffer {
  private readonly left = new Float32Array(CAPACITY);
  private readonly right = new Float32Array(CAPACITY);
  /**
   * Linux's positions less this are the places below, so when it starts anew the new sound comes
   * behind what is there.
   */
  private base = Number.NEGATIVE_INFINITY;
  /** The next to play: a whole frame, or between two of them while playing bends. */
  private read = 0;
  /** Where sound begins, after silence, and where it ends. */
  private begin = 0;
  private end = 0;
  /** Where the sound begins that it last started anew with. */
  private started = 0;
  /** Where sound that is falling silent ends, though more came to follow it. */
  private fadeEnd = 0;
  private gain = 0;
  /** What sounded before a leap, falling silent; `tail` is the next frame of it to play. */
  private readonly tailLeft = new Float32Array(FADE);
  private readonly tailRight = new Float32Array(FADE);
  private tail = FADE;
  private rate = 1;
  private isBending = false;
  private isSettling = false;
  private wanted = FIRST_LEAD;
  private average = FIRST_LEAD;
  /** Frames played in all, silence too: the loudspeaker's clock. */
  private played = 0;
  /** When sound began to come late, on that clock; -1 while it comes in time. */
  private lateSince = -1;
  private skippedAt = Number.NEGATIVE_INFINITY;
  private calm = 0;
  private least = Number.POSITIVE_INFINITY;

  /** Frames from sound's arrival until it is played, on average. */
  get lead(): number {
    return this.average;
  }

  /** Takes in `samples`, left and right in turn, whose first frame is Linux's `position`. */
  push(position: number, samples: Int16Array): void {
    if (Math.abs(position - this.base - this.end) > LONG_GAP) {
      this.base = position - this.end;
      this.startAt(this.end);
    }
    const start = position - this.base;
    const stop = start + samples.length / 2;
    const from = Math.max(start, this.end);
    if (from >= stop) return;
    if (from < this.read && !this.makeUp(from)) {
      this.begin = stop;
      this.end = stop;
      return;
    }
    this.lateSince = -1;
    this.steer(from, stop - from);
    this.write(from, stop, samples, 2 * (from - start));
  }

  /** Fills both channels with what comes next, silence where there is nothing. */
  pull(left: Float32Array, right: Float32Array): void {
    const count = left.length;
    for (let index = 0; index < count; index++) {
      const read = this.read;
      const ahead = this.soundingEnd() - read;
      let leftSample = 0;
      let rightSample = 0;
      if (read < this.begin || ahead <= 0) {
        this.gain = 0;
      } else {
        this.gain = Math.min(1, this.gain + STEP, ahead * STEP);
        leftSample = this.gain * sampleAt(this.left, read);
        rightSample = this.gain * sampleAt(this.right, read);
      }
      if (this.tail < FADE) {
        leftSample += this.tailLeft[this.tail] as number;
        rightSample += this.tailRight[this.tail] as number;
        this.tail++;
      }
      left[index] = leftSample;
      right[index] = rightSample;
      this.read = read + this.rate;
      if (this.isSettling) this.settle();
    }
    this.played += count;
  }

  /** Falls silent at once: what is here is not played any more, what still comes is. */
  hush(): void {
    this.leaveTail();
    this.begin = this.end;
  }

  private soundingEnd(): number {
    return this.read < this.fadeEnd ? this.fadeEnd : this.end;
  }

  /** Silence for as long as sound should be here before its moment, then the sound at `place`. */
  private startAt(place: number): void {
    this.leap(place - this.wanted);
    this.begin = place;
    this.end = place;
    this.started = place;
  }

  /** Goes on elsewhere, on whole frames again, while what sounds now falls silent. */
  private leap(read: number): void {
    this.leaveTail();
    this.read = read;
    this.fadeEnd = 0;
    this.average = this.wanted;
    this.straighten();
  }

  private leaveTail(): void {
    const { read, gain, tail, tailLeft, tailRight } = this;
    if (gain === 0) return;
    const length = Math.min(FADE, Math.floor(this.soundingEnd() - read));
    for (let index = 0; index < FADE; index++) {
      const share = index < length ? gain * (1 - (index + 1) / (length + 1)) : 0;
      const place = read + index;
      // On top of an older tail that has not died away yet.
      tailLeft[index] = (tailLeft[tail + index] ?? 0) + share * sampleAt(this.left, place);
      tailRight[index] = (tailRight[tail + index] ?? 0) + share * sampleAt(this.right, place);
    }
    this.tail = 0;
    this.gain = 0;
  }

  /**
   * Sound for `from` came after its moment, so nothing sounds now. A little late, it is played
   * all the same, and what follows gets as much more time; a longer hold-up costs what fell into
   * it, and what comes after it is on time again. False: the sound at `from` is not played.
   */
  private makeUp(from: number): boolean {
    this.read = Math.ceil(this.read);
    this.straighten();
    if (this.lateSince < 0) {
      const lateness = this.read - from;
      const more = lateness <= MAX_SHIFT ? lateness + MARGIN : GROWTH;
      const wanted = Math.min(MAX_LEAD, this.wanted + more);
      this.read -= wanted - this.wanted;
      this.wanted = wanted;
      this.average = wanted;
      this.lateSince = this.played;
      this.calm = 0;
      this.least = Number.POSITIVE_INFINITY;
    } else if (this.played - this.lateSince >= LATE_PATIENCE) {
      this.startAt(from);
    }
    if (this.read > from) return false;
    this.begin = from;
    this.end = from;
    return true;
  }

  /** Keeps the lead near the wanted one, with `count` frames of sound for `from` just in time. */
  private steer(from: number, count: number): void {
    if (this.read < this.started) {
      // Nothing is lost by coming sooner to what has not begun.
      this.read = Math.max(this.read, Math.min(this.started, from - this.wanted));
    }
    const lead = from - this.read;
    const isSamePile = this.played - this.skippedAt < SAME_PILE;
    if (lead > this.wanted + (isSamePile ? 0 : MAX_EXCESS)) {
      this.leap(from - this.wanted);
      this.skippedAt = this.played;
      return;
    }
    this.average += (lead - this.average) * (count / AVERAGED);
    this.relax(lead, count);
    this.bend();
  }

  /** Gives back a longer lead that was not needed for a while. */
  private relax(lead: number, count: number): void {
    this.least = Math.min(this.least, lead);
    this.calm += count;
    if (this.calm < CALM) return;
    const spare = Math.floor(this.least - MARGIN);
    if (spare > 0) {
      this.wanted = Math.max(FIRST_LEAD, this.wanted - Math.min(spare, RELAX_STEP));
    }
    this.calm = 0;
    this.least = Number.POSITIVE_INFINITY;
  }

  private bend(): void {
    const off = this.average - this.wanted;
    if (Math.abs(off) <= (this.isBending ? SETTLED : DEAD_BAND)) {
      this.isSettling = this.isBending;
      return;
    }
    this.isBending = true;
    this.isSettling = false;
    this.rate = 1 + Math.max(-MAX_BEND, Math.min(MAX_BEND, off * BEND_PER_FRAME));
  }

  /** Stops bending where it meets a whole frame, so samples leave as they came again. */
  private settle(): void {
    const whole = Math.round(this.read);
    if (Math.abs(this.read - whole) > Math.abs(this.rate - 1)) return;
    this.read = whole;
    this.straighten();
  }

  private straighten(): void {
    this.rate = 1;
    this.isBending = false;
    this.isSettling = false;
  }

  /** Stores `samples` from `index` on as the frames `from` to `stop`, after silence if need be. */
  private write(from: number, stop: number, samples: Int16Array, index: number): void {
    const { left, right } = this;
    let rise = 1;
    if (from > this.end) {
      if (this.read >= this.end) {
        this.begin = from;
      } else {
        this.fallSilent();
        rise = 0;
      }
      this.silence(this.end, from);
    }
    let slot = from % CAPACITY;
    for (let next = index; next < samples.length; next += 2) {
      if (rise < 1) rise = Math.min(1, rise + STEP);
      left[slot] = ((samples[next] as number) / 32_768) * rise;
      right[slot] = ((samples[next + 1] as number) / 32_768) * rise;
      slot = slot + 1 === CAPACITY ? 0 : slot + 1;
    }
    this.end = stop;
    // Between two frames the curve looks two ahead.
    this.silence(stop, stop + 2);
  }

  /** What is still to be played falls silent at its end. */
  private fallSilent(): void {
    const { left, right, end } = this;
    if (end - this.read < FADE) {
      // It does already.
      this.fadeEnd = end;
      return;
    }
    for (let before = 1; before < FADE; before++) {
      const slot = (end - before) % CAPACITY;
      left[slot] = (left[slot] as number) * before * STEP;
      right[slot] = (right[slot] as number) * before * STEP;
    }
  }

  private silence(from: number, to: number): void {
    const start = from % CAPACITY;
    const stop = start + to - from;
    this.left.fill(0, start, stop);
    this.right.fill(0, start, stop);
    if (stop <= CAPACITY) return;
    this.left.fill(0, 0, stop - CAPACITY);
    this.right.fill(0, 0, stop - CAPACITY);
  }
}

/** The sample at `place`; between two frames, on the curve through the four around it. */
function sampleAt(ring: Float32Array, place: number): number {
  const whole = Math.floor(place);
  const part = place - whole;
  const slot = whole % CAPACITY;
  const here = ring[slot] as number;
  if (part === 0) return here;
  const before = ring[slot === 0 ? CAPACITY - 1 : slot - 1] as number;
  const next = ring[(slot + 1) % CAPACITY] as number;
  const after = ring[(slot + 2) % CAPACITY] as number;
  const slope = (next - before) / 2;
  const curve = before - 2.5 * here + 2 * next - 0.5 * after;
  const twist = (after - before) / 2 + 1.5 * (here - next);
  return ((twist * part + curve) * part + slope) * part + here;
}
