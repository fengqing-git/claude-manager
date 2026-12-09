// What the person told a goal's 駕駛員 that its conversation does not show yet: what this window sent
// (`crew.sendGoal` answers before the words are anywhere to see), and what the goal says is in no
// conversation (`waitingMessages`), from whichever window it came. By their keys they are the same
// messages; each stays here until the conversation's queue or a row of it has it.
import { useEffect, useMemo } from 'react';
import { create } from 'zustand';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { millis } from '@/features/claudeChat/viewer/decode';
import type { ViewerEntry } from '@/features/claudeChat/viewer/viewerItems';
import type { QueuedMessage } from '@/gen/proto';
import type { CrewGoal, CrewWaitingMessage } from '@/ipc/types';
import { isKeyOf, isLeadKey } from './queueModel';

/** One message as it was sent. */
export interface Said {
  key: string;
  text: string;
  /** How many pictures it has. */
  photos?: number;
  /** When, by this computer's clock, which the daemon's rows are timed by too. */
  at: number;
}

interface Outbox {
  /** By goal, oldest first. */
  said: Readonly<Record<string, readonly Said[]>>;
}

const useOutbox = create<Outbox>(() => ({ said: {} }));
const NONE: readonly Said[] = [];
const NO_QUEUE: readonly QueuedMessage[] = [];
const NO_WAITING: readonly CrewWaitingMessage[] = [];
const NO_ROWS: readonly ViewerEntry[] = [];

/** Words this short are only known as a paragraph of their own. */
const SHORT_CHARS = 24;
const COMPARED_CHARS = 300;
/** Less of a message is never shown for the whole (`MAX_CREW_WAITING_CHARS`). */
const PREVIEW_CHARS = 500;
/** The goal's first message, among those that wait. */
export const FIRST_KEY = 'first';
/** Gone from the queue without a row that says so: its row is late at most this long. */
const ROW_LATE_MS = 4_000;
/** A conversation with nothing waiting that never showed it. */
const LOST_MS = 20_000;

/** Keeps `said`, once by its key. */
export function noteSaid(goal: string, said: Said): void {
  useOutbox.setState(({ said: all }) => {
    const kept = all[goal] ?? NONE;
    if (kept.some((each) => each.key === said.key)) return { said: all };
    return { said: { ...all, [goal]: [...kept, said] } };
  });
}

export function forgetSaid(goal: string, keys: readonly string[]): void {
  useOutbox.setState(({ said: all }) => {
    const left = (all[goal] ?? NONE).filter((each) => !keys.includes(each.key));
    if (left.length === (all[goal]?.length ?? 0)) return { said: all };
    const { [goal]: _gone, ...others } = all;
    return { said: left.length > 0 ? { ...others, [goal]: left } : others };
  });
}

/** Nothing told to `goal` is waited for any more. */
export function clearSaid(goal: string): void {
  for (const known of adopted) if (known.startsWith(`${goal} `)) adopted.delete(known);
  useOutbox.setState(({ said: { [goal]: _gone, ...others } }) => ({ said: others }));
}

const flat = (text: string) => text.split(/\s+/).filter(Boolean).join(' ');

/** How often `row` says `text`: prompts sent in a row go in as one, a blank line between. */
function timesIn(row: string, text: string): number {
  const words = flat(text).slice(0, COMPARED_CHARS);
  if (words === '') return 0;
  if (words.length >= SHORT_CHARS) return flat(row).split(words).length - 1;
  if (flat(row) === words) return 1;
  return row.split(/\n{2,}/).filter((part) => flat(part) === words).length;
}

/** The goal shows the start of a message, and so does the queue. */
function isSame(one: string, other: string): boolean {
  // Pictures that did not attach: what went in says so after the words.
  if (other !== '' && one.startsWith(`${other}\n\n[`)) return true;
  if (one === other) return true;
  const [short, long] = one.length < other.length ? [one, other] : [other, one];
  return [...short].length >= PREVIEW_CHARS && long.startsWith(short);
}

/** A row of the conversation the person wrote. */
interface SaidRow {
  at: number;
  text: string;
  photos?: number;
}

/** How often `row` says `said`; pictures alone are known by there being no words of their own. */
function saysOf({ text, photos = 0 }: SaidRow, said: Said): number {
  if (said.text !== '') return timesIn(text, said.text);
  return photos > 0 && text.trim() === '' ? 1 : 0;
}

export interface Placed {
  /** The queue's entries that are the person's own words, by entry. */
  queued: ReadonlyMap<string, Said>;
  /** Not in the conversation yet. */
  left: readonly Said[];
  /** Rows of the conversation by now. */
  read: readonly Said[];
}

/** Where each message is, by the conversation's queue and its rows; a row stands for as many as it says. */
export function placeSaid(
  said: readonly Said[],
  queue: readonly QueuedMessage[],
  rows: readonly SaidRow[],
): Placed {
  const queued = new Map<string, Said>();
  const left: Said[] = [];
  const read: Said[] = [];
  const taken = rows.map(() => new Map<string, number>());
  for (const each of said) {
    const found = rows.findIndex(
      (row, index) => row.at >= each.at && saysOf(row, each) > (taken[index]?.get(each.text) ?? 0),
    );
    if (found >= 0) {
      const counts = taken[found];
      counts?.set(each.text, (counts.get(each.text) ?? 0) + 1);
      read.push(each);
      continue;
    }
    const isFree = ({ id }: QueuedMessage) => !queued.has(id);
    const entry =
      queue.find((one) => isKeyOf(one.key, each.key) && isFree(one)) ??
      queue.find((one) => isLeadKey(one.key) && isFree(one) && isSame(one.text, each.text));
    if (entry) queued.set(entry.id, each);
    else left.push(each);
  }
  return { queued, left, read };
}

function rowsOf(entries: readonly ViewerEntry[], since: number) {
  const rows: SaidRow[] = [];
  for (const { item } of entries) {
    if (item.body.kind !== 'user') continue;
    const at = millis(item.at);
    const { text, images } = item.body;
    if (at !== null && at >= since) rows.push({ at, text, photos: images.length });
  }
  return rows;
}

/** This window's and the goal's own, each once. */
function together(said: readonly Said[], waiting: readonly CrewWaitingMessage[]): readonly Said[] {
  const known = new Set(said.map((each) => each.key));
  const others = waiting.filter((each) => !known.has(each.key)).map(asSaid);
  if (others.length === 0) return said;
  return [...others, ...said].sort((one, other) => one.at - other.at);
}

const asSaid = ({ key, text, images, at }: CrewWaitingMessage): Said => ({
  key,
  text,
  photos: images ?? 0,
  at: Date.parse(at),
});

/** Messages of the goals' own kept here already, by goal and key. */
const adopted = new Set<string>();

/** `goal`'s messages, placed; those the conversation has by now are forgotten. */
export function useSaid(
  goal: Pick<CrewGoal, 'id' | 'state' | 'waitingMessages'>,
  chatKey: string,
): Placed {
  const { id } = goal;
  const waiting = goal.waitingMessages ?? NO_WAITING;
  const sent = useOutbox((state) => state.said[id] ?? NONE);
  const queue = useChatStore((state) => state.viewers[chatKey]?.viewer.queue ?? NO_QUEUE);
  const entries = useChatStore((state) => state.viewers[chatKey]?.viewer.entries ?? NO_ROWS);
  const said = useMemo(() => together(sent, waiting), [sent, waiting]);
  const placed = useMemo(
    () => placeSaid(said, queue, said[0] ? rowsOf(entries, said[0].at) : []),
    [said, queue, entries],
  );
  // Kept here from now on, once: the goal lets go of it before the conversation shows it.
  useEffect(() => {
    for (const each of waiting) {
      const known = `${id} ${each.key}`;
      if (adopted.has(known)) continue;
      adopted.add(known);
      noteSaid(id, asSaid(each));
    }
  }, [id, waiting]);
  useEffect(() => {
    if (placed.read.length === 0) return;
    // One still on its way may be told apart from a row only beside those before it.
    if (placed.left.length + placed.queued.size > 0) return;
    forgetSaid(
      id,
      placed.read.map((each) => each.key),
    );
  }, [id, placed]);
  const isClear = goal.state === 'running' && waiting.length === 0 && queue.length === 0;
  useForgetLost(id, placed, isClear);
  return placed;
}

const wasQueued = new Set<string>();

/**
 * A lead runs, nothing waits, and no row says the words (a hook rewrote them, a page of the record
 * cut them): they went in all the same, and stop showing as waiting.
 */
function useForgetLost(goal: string, placed: Placed, isClear: boolean): void {
  useEffect(() => {
    for (const each of placed.queued.values()) wasQueued.add(each.key);
  }, [placed]);
  // Only the keys: what streams in meanwhile must not start the clocks again.
  const left = placed.left.map((each) => each.key).join(' ');
  useEffect(() => {
    if (!isClear || left === '') return;
    const timers = left.split(' ').map((key) =>
      window.setTimeout(
        () => {
          wasQueued.delete(key);
          forgetSaid(goal, [key]);
        },
        wasQueued.has(key) ? ROW_LATE_MS : LOST_MS,
      ),
    );
    return () => timers.forEach(window.clearTimeout);
  }, [goal, left, isClear]);
}
