import type { Box } from '../shell/shell';

// Where everything stands, from the corner up. Only the open card has a height of its own, which
// it is measured for; the rest are lines. Nothing here touches the page, so what is drawn and
// what the shell is told of it are one and the same.

/** A card folded to its line. */
export const ROW = 44;
export const GAP = 8;
/** What tops the pile: how many more there are, or the list's buttons. */
export const PILL = 30;
/** As many cards as the pile shows at most. */
export const MOST = 3;

/** As in notice.css: the window's margin right and below, and its cards' width. */
export const EDGE = 16;
export const WIDTH = 360;
/** Room over the pile for its shadow. */
export const ROOM_ABOVE = 28;
/** The list fades out at its top, under its buttons: from here down a card can be read. */
export const CLEAR = 42;

export interface PileInput {
  /** The one nearest the corner first. */
  ids: readonly string[];
  openId: string | null;
  /** How high the open card would be with all of it in sight; absent until it is measured. */
  openHeight: number | undefined;
  /** As high as the pile may be. */
  room: number;
  isListing: boolean;
  /** Notices the daemon has beyond the cards. */
  beyond: number;
}

export interface Slot {
  id: string;
  /** From the pile's foot to the card's. */
  y: number;
  height: number;
  isOpen: boolean;
  /** Not all of the open card fits: it scrolls inside. */
  isTight: boolean;
}

export interface Pile {
  slots: readonly Slot[];
  /** All cards' height, one on top of the other. */
  height: number;
  /** The part of it in sight, less only in a list that scrolls. */
  view: number;
  /** From the pile's foot to the pill's; null without one. */
  pill: number | null;
  /** How many notices don't show. */
  hidden: number;
}

function stacked(input: PileInput, ids: readonly string[], openHeight: number, isTight: boolean) {
  const slots: Slot[] = [];
  let y = 0;
  for (const id of ids) {
    const isOpen = id === input.openId;
    const height = isOpen ? openHeight : ROW;
    slots.push({ id, y, height, isOpen, isTight: isOpen && isTight });
    y += height + GAP;
  }
  return { slots, height: Math.max(0, y - GAP) };
}

/** The first `count` cards; the open one is always among them, in the last one's place. */
function shownOf({ ids, openId }: PileInput, count: number): readonly string[] {
  const shown = ids.slice(0, count);
  if (openId === null || shown.includes(openId) || !ids.includes(openId)) return shown;
  return [...shown.slice(0, count - 1), openId];
}

function listOf(input: PileInput, natural: number): Pile {
  const most = Math.max(ROW, input.room - PILL - GAP);
  const isTight = natural > most;
  const { slots, height } = stacked(input, input.ids, Math.min(natural, most), isTight);
  const view = Math.min(height, most);
  return { slots, height, view, pill: view + GAP, hidden: 0 };
}

/** The pile that fits: as many cards as there is room for, the open one whole before all. */
export function layoutPile(input: PileInput): Pile {
  const { ids, beyond, room } = input;
  if (ids.length === 0) return { slots: [], height: 0, view: 0, pill: null, hidden: 0 };
  const natural = Math.max(ROW, input.openHeight ?? ROW);
  if (input.isListing) return listOf(input, natural);
  const total = ids.length + beyond;
  for (let count = Math.min(MOST, ids.length); count >= 1; count -= 1) {
    const hidden = total - count;
    const top = hidden > 0 ? PILL + GAP : 0;
    const { slots, height } = stacked(input, shownOf(input, count), natural, false);
    if (height + top <= room) {
      return { slots, height, view: height, pill: hidden > 0 ? height + GAP : null, hidden };
    }
  }
  const hidden = total - 1;
  const most = Math.max(ROW, room - (hidden > 0 ? PILL + GAP : 0));
  const { slots, height } = stacked(input, shownOf(input, 1), most, true);
  return { slots, height, view: height, pill: hidden > 0 ? height + GAP : null, hidden };
}

/** Where the pile takes clicks, as the shell is told; `pillWidth` as it was measured. */
export function boxesOf(
  pile: Pile,
  isListing: boolean,
  pillWidth: number,
  page: { width: number; height: number },
): Box[] {
  const x = page.width - EDGE - WIDTH;
  const foot = page.height - EDGE;
  const boxes: Box[] = isListing
    ? [{ x, y: foot - pile.view, width: WIDTH, height: pile.view }]
    : pile.slots.map((slot) => ({
        x,
        y: foot - slot.y - slot.height,
        width: WIDTH,
        height: slot.height,
      }));
  if (pile.slots.length === 0) return [];
  if (pile.pill !== null) {
    const width = Math.min(WIDTH, Math.ceil(pillWidth));
    boxes.push({
      x: x + (WIDTH - width) / 2,
      y: foot - pile.pill - PILL,
      width,
      height: PILL,
    });
  }
  return boxes;
}

const isSame = (a: Box, b: Box) =>
  a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height;

/** Those of `a` that `b` has not. */
export function without(a: readonly Box[], b: readonly Box[]): Box[] {
  return a.filter((box) => !b.some((each) => isSame(box, each)));
}
