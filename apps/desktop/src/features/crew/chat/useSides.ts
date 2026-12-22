// 對話's two sides as the window and the person have them. With room for them they are columns, and
// the person hides and shows each from the conversation's head, which is remembered. In a narrow
// window they lie over the conversation instead, opened on request.
import { type RefObject, useEffect, useRef, useState } from 'react';
import { getUiPreferences, setUiPreferences, useUiPreferences } from '@/app/uiPreferences';
import type { PanelMode, SideColumn } from './chatColumns';
import { followListRequests } from './showList';
import { narrowOf, useNarrow } from './useNarrow';

/** `hidden`: put away by the person; `drawer`: over the conversation, out only when asked for. */
export type SideState = 'column' | 'hidden' | 'drawer';

type Refs<Element> = Readonly<Record<SideColumn, RefObject<Element | null>>>;

export interface Sides {
  mode: PanelMode;
  states: Readonly<Record<SideColumn, SideState>>;
  boxes: Refs<HTMLDivElement>;
  /** What each side is shown and hidden with, one button at a time. */
  toggles: Refs<HTMLButtonElement>;
  /** The drawer that is out. */
  open: SideColumn | null;
  /** The hidden panel is out for what is open in it, and goes with it. */
  isPeek: boolean;
  /** It was hidden before: it fades in as it comes back. */
  returns: Readonly<Record<SideColumn, boolean>>;
  /** Presses a side's button. */
  press: (side: SideColumn) => void;
  hide: (side: SideColumn) => void;
  /** Closes the drawer that is out, and what is open in it. */
  close: () => void;
  /** Another goal was picked: a drawer asked for has done its part. */
  settle: () => void;
  /** Closes what is open in the panel: its list is back, or it goes where it was hidden. */
  back: () => void;
  /** Closes what is open in the panel and has its list out, hidden before or not. */
  showList: () => void;
}

const COLLAPSED = { goals: 'crewGoalsCollapsed', panel: 'crewPanelCollapsed' } as const;

function bringPanelBack(): void {
  if (getUiPreferences().crewPanelCollapsed) setUiPreferences({ crewPanelCollapsed: false });
}

/** Where the keyboard was in `box`, or nowhere, it goes to `opener` if still there, else to `toggle`. */
function giveBack(box: HTMLElement | null, opener: Element | null, toggle: HTMLElement | null) {
  const active = document.activeElement;
  const isLost = active === null || active === document.body;
  if (!isLost && !box?.contains(active)) return;
  const isThere =
    opener instanceof HTMLElement &&
    opener.isConnected &&
    opener !== document.body &&
    opener.closest('[inert], [hidden]') === null &&
    !box?.contains(opener);
  (isThere ? opener : toggle)?.focus({ preventScroll: true });
}

export function useSides(
  project: string,
  chat: RefObject<HTMLElement | null>,
  /** What is open in the panel rather than its list, a task or a thread, by a key of its own. */
  inPanel: string | null,
  /** Closes that. */
  onLeave: () => void,
): Sides {
  const mode: PanelMode = inPanel === null ? 'list' : 'task';
  const { crewGoalsCollapsed, crewPanelCollapsed } = useUiPreferences();
  const boxes = { goals: useRef<HTMLDivElement>(null), panel: useRef<HTMLDivElement>(null) };
  const toggles = {
    goals: useRef<HTMLButtonElement>(null),
    panel: useRef<HTMLButtonElement>(null),
  };

  // Hidden with something open in it, the panel goes at once rather than as the address follows.
  const [leaving, setLeaving] = useState<string | null>(null);
  if (leaving !== null && leaving !== inPanel) setLeaving(null);
  const isPanelHidden = crewPanelCollapsed && (inPanel === null || inPanel === leaving);
  const { isGoalsDrawer, isPanelDrawer } = useNarrow(chat, mode, isPanelHidden);
  const states: Record<SideColumn, SideState> = {
    goals: isGoalsDrawer ? 'drawer' : crewGoalsCollapsed ? 'hidden' : 'column',
    panel: isPanelDrawer ? 'drawer' : isPanelHidden ? 'hidden' : 'column',
  };
  const returns = useRef({ goals: false, panel: false }).current;
  if (states.goals === 'hidden') returns.goals = true;
  if (states.panel === 'hidden') returns.panel = true;

  // A side that fits again is no drawer; a task at the side opens the drawer by itself.
  const [asked, setAsked] = useState<SideColumn | null>(null);
  const open =
    isPanelDrawer && inPanel !== null
      ? 'panel'
      : asked === 'goals' && isGoalsDrawer
        ? 'goals'
        : asked === 'panel' && isPanelDrawer
          ? 'panel'
          : null;

  useEffect(
    () =>
      followListRequests(project, () => {
        // Measured now: as 對話 shows, the first drawing does not know its width yet.
        const width = chat.current?.getBoundingClientRect().width ?? 0;
        if (narrowOf(window.innerWidth, width, 'list').isPanelDrawer) setAsked('panel');
        else bringPanelBack();
      }),
    [project, chat],
  );

  // A side opened over the conversation takes the keyboard; closed, it gives it back.
  const opened = useRef<SideColumn | null>(null);
  const opener = useRef<Element | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the refs are stable.
  useEffect(() => {
    const before = opened.current;
    opened.current = open;
    if (open && open !== before) {
      opener.current = document.activeElement;
      const box = boxes[open].current;
      if (!box?.contains(document.activeElement)) box?.focus({ preventScroll: true });
    } else if (before && !open) {
      giveBack(boxes[before].current, opener.current, toggles[before].current);
    }
  }, [open]);

  // A hidden panel that comes out beside it leaves the keyboard where it is, and gives it back too.
  const isPeek = states.panel === 'column' && crewPanelCollapsed;
  const isGone = states.panel === 'hidden';
  const peeker = useRef<Element | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the refs are stable; each task opened there may come from another place.
  useEffect(() => {
    const active = document.activeElement;
    if (isPeek) {
      // One opened from within it, which may have lost the keyboard, came from the same place.
      const isInside = active === document.body || boxes.panel.current?.contains(active) === true;
      if (!isInside || peeker.current === null) peeker.current = active;
      return;
    }
    const from = peeker.current;
    peeker.current = null;
    if (from && isGone) giveBack(boxes.panel.current, from, toggles.panel.current);
  }, [isPeek, isGone, inPanel]);

  const hide = (side: SideColumn) => {
    // Where the keyboard was in what goes, it goes to what brings it back.
    if (boxes[side].current?.contains(document.activeElement)) {
      toggles[side].current?.focus({ preventScroll: true });
    }
    setUiPreferences({ [COLLAPSED[side]]: true });
    if (side === 'goals' || inPanel === null) return;
    setLeaving(inPanel);
    onLeave();
  };

  return {
    mode,
    states,
    boxes,
    toggles,
    open,
    isPeek,
    returns,
    hide,
    press: (side) => {
      if (states[side] === 'column') hide(side);
      else if (states[side] === 'hidden') setUiPreferences({ [COLLAPSED[side]]: false });
      else setAsked(side === 'goals' && open === 'goals' ? null : side);
    },
    close: () => {
      setAsked(null);
      if (inPanel !== null) onLeave();
    },
    settle: () => setAsked(null),
    back: () => {
      if (isPanelDrawer) setAsked('panel');
      onLeave();
    },
    showList: () => {
      if (isPanelDrawer) setAsked('panel');
      else bringPanelBack();
      onLeave();
    },
  };
}
