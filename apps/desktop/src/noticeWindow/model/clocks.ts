import type { Card } from './desk';
import { hasWords } from './entry';

// What a card does by itself, and how long it takes to.

/** An answer picked or typed can be taken back for this long. */
export const UNDO_MS = 3000;
/** The check mark is read at a glance. */
const SENT_MS = 900;
/** 「在 App 裡等你」, said once ever. */
const TOLD_MS = 3400;
/** That somebody else dealt with it. */
const TAKEN_BACK_MS = 2800;
/** What is left to a card at least once the pointer went out of it. */
export const LINGER_MS = 3000;
/** The list of everything folds again once nobody is at it. */
export const LIST_MS = 8000;

export type Due = { after: number; what: 'send' | 'drop' };

/** What comes next for a card by itself; null while it waits for the person or the daemon. */
export function dueOf({ entry, why }: Card): Due | null {
  switch (entry.phase.kind) {
    case 'counting':
      return { after: UNDO_MS, what: 'send' };
    case 'sent':
      return { after: SENT_MS, what: 'drop' };
    case 'told':
      return { after: TOLD_MS, what: 'drop' };
    case 'open':
      return why !== null && !hasWords(entry) ? { after: TAKEN_BACK_MS, what: 'drop' } : null;
    default:
      return null;
  }
}

/**
 * How long the cards that ask for nothing still stay. Time counts only while they are in sight
 * and nobody is at them; `now` is any clock that never goes back.
 */
export class Stays {
  private readonly left = new Map<string, number>();
  private since: number | null = null;

  /** Takes in what is on screen now; time runs from here while `isRunning`. */
  update(stays: ReadonlyMap<string, number>, isRunning: boolean, now: number): void {
    this.pass(now);
    for (const id of this.left.keys()) if (!stays.has(id)) this.left.delete(id);
    for (const [id, stay] of stays) if (!this.left.has(id)) this.left.set(id, stay);
    // Whoever was at the cards gets a moment to look away before one goes.
    if (isRunning && this.since === null) {
      for (const [id, left] of this.left) this.left.set(id, Math.max(left, LINGER_MS));
    }
    this.since = isRunning ? now : null;
  }

  private pass(now: number): void {
    if (this.since === null) return;
    const passed = now - this.since;
    this.since = now;
    for (const [id, left] of this.left) this.left.set(id, left - passed);
  }

  /** How long until the next one's time is up; null while none runs. */
  next(): number | null {
    if (this.since === null || this.left.size === 0) return null;
    return Math.max(0, Math.min(...this.left.values()));
  }

  /** Those whose time is up. */
  over(now: number): string[] {
    this.pass(now);
    return [...this.left].filter(([, left]) => left <= 0).map(([id]) => id);
  }
}
