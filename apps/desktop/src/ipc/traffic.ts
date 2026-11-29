import type { TrafficSample } from './types';

/** Both directions under this many bytes a second: the account is quiet. */
export const QUIET_RATE = 1000;
/** Quiet this many samples in a row before a busy readout calms down, so it doesn't flicker. */
export const QUIET_AFTER = 3;
/** Samples kept for the chart: a minute, at one a second. */
export const TRAFFIC_HISTORY = 60;

/** The latest sample of an account, and how long it has been quiet. */
export interface TrafficReading {
  sample: TrafficSample;
  /** Samples in a row with both directions under `QUIET_RATE`. */
  quietFor: number;
  /** Bytes a second, both directions together, oldest first. Quiet samples count as none. */
  history: readonly number[];
}

/** Folds the next sample in; a first quiet sample counts as idle at once. */
export function readTraffic(
  previous: TrafficReading | null | undefined,
  sample: TrafficSample,
): TrafficReading {
  const isQuiet = sample.up < QUIET_RATE && sample.down < QUIET_RATE;
  const quietFor = isQuiet ? (previous ? previous.quietFor + 1 : QUIET_AFTER) : 0;
  const moved = isQuiet ? 0 : sample.up + sample.down;
  return {
    sample,
    quietFor,
    history: [...(previous?.history ?? []), moved].slice(-TRAFFIC_HISTORY),
  };
}

export function isIdle(reading: TrafficReading): boolean {
  return reading.quietFor >= QUIET_AFTER;
}
