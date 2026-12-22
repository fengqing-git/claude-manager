import { describe, expect, it } from 'vitest';
import { SoundBuffer } from './soundBuffer';
import { SOUND_RATE } from './soundChunk';

const MS = SOUND_RATE / 1000;
/** Linux sends 20 ms at once; the audio thread asks for 128 frames at once. */
const CHUNK_MS = 20;
const QUANTUM = 128;
/** Linux's clock when a test begins. */
const START = 3_000_000_000;

/** 440 Hz: eleven turns fill 1200 frames. */
const TURNS = Int16Array.from(
  { length: 1_200 },
  (_, frame) => 12_000 * Math.sin((2 * Math.PI * 11 * frame) / 1_200),
);
const tone = (frame: number) => TURNS[frame % 1_200] as number;
/** Its steepest step from one sample to the next, and two fades at once on top. */
const SMOOTH = (12_000 / 32_768) * ((2 * Math.PI * 440) / SOUND_RATE + 2 / (3 * MS));
/** Another value for every frame, never 0. */
const noise = (frame: number) => Math.imul(frame, 2_654_435_761) >> 17 || 1;

interface Arrival {
  /** On the loudspeaker's clock, in milliseconds. */
  at: number;
  position: number;
  samples: Int16Array;
}

interface Delivery {
  /** How long the 20 ms made at `made` are on their way; null: silence, which is not sent. */
  delay?: (made: number) => number | null;
  value?: (frame: number) => number;
  /** How much faster Linux's clock runs than the loudspeaker's. */
  speed?: number;
  start?: number;
}

/** What arrives of `milliseconds` of sound, in the order it was sent. */
function sent(
  milliseconds: number,
  { delay = () => 3, value = tone, speed = 1, start = START }: Delivery = {},
): Arrival[] {
  const arrivals: Arrival[] = [];
  let at = 0;
  for (let made = 0; made < milliseconds; made += CHUNK_MS) {
    const late = delay(made);
    if (late === null) continue;
    at = Math.max(at, (made + late) / speed);
    const position = start + made * MS;
    const samples = new Int16Array(2 * CHUNK_MS * MS);
    for (let index = 0; index < samples.length; index += 2) {
      samples[index] = value(position + index / 2);
      samples[index + 1] = -value(position + index / 2);
    }
    arrivals.push({ at, position, samples });
  }
  return arrivals;
}

function play(arrivals: Arrival[], milliseconds: number) {
  const buffer = new SoundBuffer();
  return { ...listen(buffer, arrivals, milliseconds), buffer };
}

/** What the loudspeaker gets from `buffer` for that long; `before` runs ahead of each quantum. */
function listen(
  buffer: SoundBuffer,
  arrivals: Arrival[],
  milliseconds: number,
  before?: (at: number) => void,
) {
  const length = Math.floor((milliseconds * MS) / QUANTUM) * QUANTUM;
  const left = new Float32Array(length);
  const right = new Float32Array(length);
  let next = 0;
  for (let from = 0; from < length; from += QUANTUM) {
    for (; (arrivals[next]?.at ?? Number.POSITIVE_INFINITY) * MS <= from; next++) {
      const { position, samples } = arrivals[next] as Arrival;
      buffer.push(position, samples);
    }
    before?.(from / MS);
    buffer.pull(left.subarray(from, from + QUANTUM), right.subarray(from, from + QUANTUM));
  }
  return { left, right };
}

/** How long it is silent between sounds, each time, in milliseconds. */
function silences(samples: Float32Array): number[] {
  const found: number[] = [];
  let last = -1;
  for (let frame = 0; frame < samples.length; frame++) {
    if (samples[frame] === 0) continue;
    if (last >= 0 && frame - last > MS) found.push(Math.round((frame - last) / MS));
    last = frame;
  }
  return found;
}

function steepest(samples: Float32Array): number {
  let step = 0;
  let last = 0;
  for (const sample of samples) {
    step = Math.max(step, Math.abs(sample - last));
    last = sample;
  }
  return step;
}

/** A hold-up of `length` at `at`: all that was made meanwhile arrives at its end. */
const heldUp = (at: number, length: number) => (made: number) =>
  made >= at && made < at + length ? at + length - made : 3;

describe('SoundBuffer', () => {
  it('is silent until sound comes', () => {
    const { left, right } = play([], 20);
    expect(left.every((sample) => sample === 0)).toBe(true);
    expect(right.every((sample) => sample === 0)).toBe(true);
  });

  it('plays sound 100 ms after it came, every sample as it was', () => {
    const { left, right } = play(sent(2_000, { value: noise }), 2_000);
    const first = left.findIndex((sample) => sample !== 0);
    expect(first / MS).toBeGreaterThan(100);
    expect(first / MS).toBeLessThan(107);
    let changed = 0;
    // After the 3 ms in which it rises from silence.
    for (let frame = first + 3 * MS; frame < left.length; frame++) {
      const sample = noise(START + frame - first) / 32_768;
      if (left[frame] !== sample || right[frame] !== -sample) changed++;
    }
    expect(changed).toBe(0);
  });

  it('takes up an uneven delivery', () => {
    const { left } = play(sent(20_000, { delay: (made) => (made * 7) % 86 }), 20_000);
    expect(silences(left)).toEqual([]);
    expect(steepest(left)).toBeLessThan(SMOOTH);
  });

  it('is silent for as long as Linux was', () => {
    const pause = (made: number) => (made >= 1_000 && made < 1_100 ? null : 3);
    const { left, buffer } = play(sent(2_000, { delay: pause }), 2_000);
    expect(silences(left)).toEqual([100]);
    expect(steepest(left)).toBeLessThan(SMOOTH);
    expect(buffer.lead / MS).toBeCloseTo(100, -1);
  });

  it('starts anew after a long pause', () => {
    const pause = (made: number) => (made >= 1_000 && made < 5_000 ? null : 3);
    const { left, buffer } = play(sent(6_000, { delay: pause }), 6_000);
    expect(silences(left)).toEqual([4_000]);
    expect(buffer.lead / MS).toBeCloseTo(100, -1);
  });

  it('gives late sound more time, once, and takes it back when all goes well', () => {
    const buffer = new SoundBuffer();
    let longest = 0;
    const { left } = listen(buffer, sent(60_000, { delay: heldUp(2_000, 130) }), 60_000, () => {
      longest = Math.max(longest, buffer.lead / MS);
    });
    expect(silences(left)).toHaveLength(1);
    expect(silences(left)[0]).toBeLessThan(50);
    expect(steepest(left)).toBeLessThan(SMOOTH);
    expect(longest).toBeGreaterThan(135);
    expect(buffer.lead / MS).toBeLessThan(115);
  });

  it('loses only what fell into a longer hold-up, and is no later after it', () => {
    const { left, buffer } = play(sent(4_000, { delay: heldUp(2_000, 500) }), 4_000);
    expect(silences(left)).toEqual([400]);
    expect(steepest(left)).toBeLessThan(SMOOTH);
    expect(buffer.lead / MS).toBeLessThan(125);
  });

  it('comes to terms with hold-ups that go on, at 200 ms at most', () => {
    const everySecond = (length: number) => (made: number) => heldUp(500, length)(made % 1_000);
    const short = play(sent(20_000, { delay: everySecond(150) }), 20_000);
    expect(silences(short.left).length).toBeLessThan(6);
    expect(short.buffer.lead / MS).toBeLessThan(200);

    const long = play(sent(20_000, { delay: everySecond(400) }), 20_000);
    expect(silences(long.left)).toHaveLength(20);
    expect(steepest(long.left)).toBeLessThan(SMOOTH);
    expect(long.buffer.lead / MS).toBeLessThan(205);
  });

  it('starts anew when the way here has become longer', () => {
    const { left } = play(sent(5_000, { delay: (made) => (made < 2_000 ? 3 : 203) }), 5_000);
    expect(silences(left)).toHaveLength(1);
    expect(silences(left)[0]).toBeLessThan(350);
    expect(steepest(left)).toBeLessThan(SMOOTH);
  });

  it.each([
    ['skips old sound when the loudspeaker stood still for long', 500],
    ['catches up by and by when it was short', 40],
  ])('%s', (_, still) => {
    const arrivals = sent(12_000).map((arrival) => ({
      ...arrival,
      at: arrival.at < 1_500 ? arrival.at : Math.max(1_500, arrival.at - still),
    }));
    const { left, buffer } = play(arrivals, 11_000);
    expect(silences(left)).toEqual([]);
    expect(steepest(left)).toBeLessThan(SMOOTH);
    expect(buffer.lead / MS).toBeLessThan(115);
  });

  it('plays the beginning although the loudspeaker needed a while to start', () => {
    const arrivals = sent(1_000, { value: noise }).map((arrival) => ({
      ...arrival,
      at: Math.max(0, arrival.at - 180),
    }));
    const { left } = play(arrivals, 500);
    expect(left[3 * MS]).toBe(noise(START + 3 * MS) / 32_768);
  });

  it.each([1.0005, 0.9995])('keeps pace with a clock that runs at %s', (speed) => {
    const { left, buffer } = play(sent(60_000, { speed }), 59_000);
    expect(silences(left)).toEqual([]);
    expect(steepest(left)).toBeLessThan(SMOOTH);
    expect(Math.abs(buffer.lead / MS - 100)).toBeLessThan(12);
  });

  it('falls silent when hushed and plays what comes after that', () => {
    const buffer = new SoundBuffer();
    const arrivals = sent(3_000).filter(({ at }) => at < 1_000 || at >= 1_300);
    let isHushed = false;
    const { left } = listen(buffer, arrivals, 2_900, (at) => {
      if (isHushed || at < 1_000) return;
      isHushed = true;
      buffer.hush();
    });
    // The pause, and the 100 ms that waited to be played when it began.
    expect(silences(left)).toHaveLength(1);
    expect(Math.abs((silences(left)[0] ?? 0) - 400)).toBeLessThan(6);
    expect(steepest(left)).toBeLessThan(SMOOTH);
  });

  it('goes on when Linux’s clock begins anew', () => {
    const again = sent(1_000, { start: 0 }).map((arrival) => ({
      ...arrival,
      at: arrival.at + 1_000,
    }));
    const { left } = play([...sent(1_000), ...again], 1_900);
    expect(silences(left)).toHaveLength(1);
    expect(silences(left)[0]).toBeLessThan(110);
    expect(steepest(left)).toBeLessThan(SMOOTH);
  });

  it('takes each frame once, however the pieces overlap', () => {
    const arrivals = sent(1_000, { value: noise });
    const { left } = play(arrivals, 1_000);
    const twice = arrivals.flatMap((arrival) => [arrival, arrival]);
    expect(play(twice, 1_000).left).toEqual(left);
  });
});
