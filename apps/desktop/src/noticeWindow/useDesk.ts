import { useEffect, useLayoutEffect, useMemo, useReducer, useRef } from 'react';
import { carriesNote, failureOf, mayRetry, newKey, sendReply } from './answer/send';
import { dueOf } from './model/clocks';
import {
  blankDesk,
  type Card,
  type DeskAction,
  type DeskState,
  isOver,
  reduceDesk,
} from './model/desk';
import { hasWords, type Reply } from './model/entry';
import { Pictures } from './shell/pictures';
import type { NoticeLook, NoticeShell } from './shell/shell';

/** What the person can do at the cards. */
export interface DeskActs {
  readonly pictures: Pictures;
  /** Shows that card in full, and folds the one that did. */
  expand(id: string): void;
  list(isListing: boolean): void;
  /** The cards came to stand elsewhere: presses wait again. */
  moved(): void;
  type(id: string, text: string): void;
  pick(id: string, label: string): void;
  /** The question's answer is complete: the next one, or all of them in a moment. */
  submit(id: string, isTyped: boolean): void;
  turn(id: string, by: 1 | -1): void;
  /** Sends a decision; one that can't carry the words typed beside it asks first. */
  decide(id: string, reply: Reply): void;
  retry(id: string): void;
  /** Takes back what is not sent yet. */
  back(id: string): void;
  putAway(id: string): void;
  /** Everything but what has words half written in it. */
  putAllAway(): void;
  /** A card's time was up: it leaves, and still counts as not seen. */
  expire(ids: readonly string[]): void;
  /** Leads there in the app. */
  go(id: string): void;
  keyboard(isWanted: boolean): void;
}

const TOLD = 'cm.notices.told';

/** Whether 「稍後」 was explained on this computer; it is, from now on. */
function wasTold(): boolean {
  try {
    if (localStorage.getItem(TOLD) !== null) return true;
    localStorage.setItem(TOLD, '1');
    return false;
  } catch {
    return true;
  }
}

function actsOf(
  shell: NoticeShell,
  dispatch: (action: DeskAction) => void,
  current: () => DeskState,
): DeskActs {
  const cardOf = (id: string) => current().cards.find((card) => card.id === id);

  /** Tells the daemon; a card it did not hear about comes back. */
  const dismiss = (cards: readonly Card[], isSeen: boolean) => {
    // One it took back is no longer its to put away, and the id may stand for another by now.
    const asked = cards.filter(({ why }) => why === null);
    if (asked.length === 0) return;
    const ids = asked.map(({ notice }) => notice.id);
    shell
      .call('deskNotice.dismiss', { ids, ...(isSeen ? { isSeen } : {}) })
      .catch(() => dispatch({ type: 'restored', ids: asked.map(({ id }) => id) }));
  };

  const send = async ({ id, notice }: Card, reply: Reply, key: string) => {
    dispatch({ type: 'sending', id, reply });
    try {
      const outcome = await sendReply(shell, notice, reply, key);
      dispatch({ type: 'settled', id, outcome });
      if (notice.group === 'needsYou') return;
      // Written back to, it was read; that the daemon did not hear so is no reason to return.
      const read = { ids: [notice.id], isSeen: true };
      shell.call('deskNotice.dismiss', read).catch(() => undefined);
    } catch (error) {
      const failure = failureOf(error);
      if (failure.kind === 'beaten') dispatch({ type: 'beaten', id });
      else if (failure.kind === 'early') dispatch({ type: 'returned', id });
      else {
        const { problem } = failure;
        dispatch({ type: 'refused', id, problem, key: problem === 'offline' ? key : null });
      }
    }
  };

  const isPastSaving = ({ entry, why }: Card) => entry.phase.kind === 'parting' || why !== null;

  return {
    pictures: new Pictures(shell),
    expand: (id) => dispatch({ type: 'opened', id }),
    list: (isListing) => dispatch({ type: 'listed', isListing }),
    moved: () => dispatch({ type: 'moved' }),
    type: (id, text) => dispatch({ type: 'typed', id, text }),
    pick(id, label) {
      if (current().isConnected) dispatch({ type: 'picked', id, label });
    },
    submit(id, isTyped) {
      if (current().isConnected) dispatch({ type: 'submitted', id, isTyped });
    },
    turn: (id, by) => dispatch({ type: 'turned', id, by }),
    decide(id, reply) {
      const card = cardOf(id);
      if (!card || !current().isConnected) return;
      const { phase } = card.entry;
      if (phase.kind === 'sending' || phase.kind === 'sent') return;
      const isYes = reply.kind === 'allow' || reply.kind === 'startPlan';
      const isWarned = phase.kind === 'wordless';
      if (isYes && !isWarned && hasWords(card.entry) && !carriesNote(card.notice.answer)) {
        dispatch({ type: 'warned', id, of: 'wordless' });
        return;
      }
      void send(card, reply, newKey());
    },
    retry(id) {
      const card = cardOf(id);
      const phase = card?.entry.phase;
      if (!card || !current().isConnected) return;
      if (phase?.kind !== 'failed' || !mayRetry(phase.problem)) return;
      void send(card, phase.reply, phase.key ?? newKey());
    },
    back: (id) => dispatch({ type: 'returned', id }),
    putAway(id) {
      const card = cardOf(id);
      if (!card) return;
      if (hasWords(card.entry) && !isPastSaving(card)) {
        dispatch({ type: 'warned', id, of: 'parting' });
        return;
      }
      const isWaiting = card.notice.group === 'needsYou';
      const isTold = isWaiting && card.why === null && !wasTold();
      dispatch({ type: 'putAway', ids: [id], isTold });
      dismiss([card], !isWaiting);
    },
    putAllAway() {
      const cards = current().cards.filter(
        ({ entry }) => !hasWords(entry) && ['open', 'failed'].includes(entry.phase.kind),
      );
      const those = (isWaiting: boolean) =>
        cards.filter(({ notice }) => (notice.group === 'needsYou') === isWaiting);
      dispatch({ type: 'putAway', ids: cards.map(({ id }) => id) });
      dismiss(those(true), false);
      dismiss(those(false), true);
    },
    expire(ids) {
      const cards = current().cards.filter(({ id }) => ids.includes(id));
      dispatch({ type: 'putAway', ids });
      dismiss(cards, false);
    },
    go(id) {
      const card = cardOf(id);
      if (!card) return;
      shell.open(card.notice.opens).catch((error: unknown) => console.error(error));
      // What needs the person stays until it is dealt with, there or here.
      const isWaiting = card.notice.group === 'needsYou' && !isOver(card);
      if (isWaiting || hasWords(card.entry)) return;
      dispatch({ type: 'putAway', ids: [id] });
      dismiss([card], true);
    },
    keyboard(isWanted) {
      if (!isWanted || !current().hasKeyboard) shell.keyboard(isWanted);
    },
  };
}

/** Runs what each card does by itself. A card that changes starts anew. */
function useClocks(cards: readonly Card[], due: (card: Card, what: 'send' | 'drop') => void) {
  const latest = useRef(due);
  const timers = useRef(new Map<string, { of: Card['entry']['phase']; timer: number }>());
  useLayoutEffect(() => {
    latest.current = due;
  }, [due]);
  useEffect(() => {
    const running = timers.current;
    const present = new Map(cards.map((card) => [card.id, card]));
    for (const [id, { of, timer }] of running) {
      const card = present.get(id);
      if (card && card.entry.phase === of && dueOf(card)) continue;
      window.clearTimeout(timer);
      running.delete(id);
    }
    for (const card of cards) {
      const next = dueOf(card);
      if (!next || running.has(card.id)) continue;
      const timer = window.setTimeout(() => {
        running.delete(card.id);
        latest.current(card, next.what);
      }, next.after);
      running.set(card.id, { of: card.entry.phase, timer });
    }
  }, [cards]);
  useEffect(() => {
    const running = timers.current;
    return () => {
      for (const { timer } of running.values()) window.clearTimeout(timer);
      running.clear();
    };
  }, []);
}

export interface Desk {
  state: DeskState;
  acts: DeskActs;
}

/** The window's cards: what the shell tells of them, and what the person does. */
export function useDesk(shell: NoticeShell, look: NoticeLook): Desk {
  const [state, dispatch] = useReducer(reduceDesk, look, blankDesk);
  const latest = useRef(state);
  useLayoutEffect(() => {
    latest.current = state;
  }, [state]);
  const acts = useMemo(() => actsOf(shell, dispatch, () => latest.current), [shell]);
  useEffect(() => shell.start((message) => dispatch({ type: 'heard', message })), [shell]);
  useClocks(state.cards, ({ id, entry: { phase } }, what) => {
    const now = latest.current.cards.find((card) => card.id === id);
    if (now?.entry.phase !== phase) return;
    if (what === 'drop') dispatch({ type: 'dropped', id });
    else if (phase.kind === 'counting') acts.decide(id, phase.reply);
  });
  return { state, acts };
}
