/**
 * A critically damped spring, solved in closed form: it never overshoots, picks up from any
 * speed when its target moves, and is close enough to rest after about half a second.
 */
export const OMEGA = 15;

export interface SpringState {
  value: number;
  velocity: number;
}

/** Where a spring released at `from` with `velocity` toward `to` is after `seconds`. */
export function springAt(
  from: number,
  velocity: number,
  to: number,
  seconds: number,
  omega = OMEGA,
): SpringState {
  const offset = from - to;
  const decay = Math.exp(-omega * seconds);
  const lead = velocity + omega * offset;
  return {
    value: to + (offset + lead * seconds) * decay,
    velocity: (velocity - omega * lead * seconds) * decay,
  };
}
