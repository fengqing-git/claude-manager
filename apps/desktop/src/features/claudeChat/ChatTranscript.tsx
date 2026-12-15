import { ArrowDown } from 'lucide-react';
import {
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import styles from './ChatTranscript.module.css';
import type { ChatItem } from './chatModel';
import { useChatStore } from './chatStore';
import { FindRevealContext } from './find/findReveal';
import { useFindHighlights } from './find/useFindHighlights';
import { useTranscriptFind } from './find/useTranscriptFind';
import { ICON_SM } from './kit/icons';
import { CompanyAnnouncement } from './org/CompanyAnnouncement';
import { PlanCard } from './PlanCard';
import { PluginChatNote } from './PluginChatNote';
import { StatusLine } from './StatusLine';
import {
  arrivedBelow,
  contentTop,
  type EndMark,
  glideDown,
  lastItemOf,
  stopGlide,
} from './transcript/followGlide';
import { HoldFollowingContext } from './transcript/holdFollowing';
import { useKeptRows, useKeptSegments } from './transcript/keptRows';
import { openingPromptId, type Row, rowIndexOf } from './transcript/rows';
import { DrawnRow, type RowContext, TurnView } from './transcript/TurnView';
import { useMessageLinks } from './useMessageLinks';
import { showEarlier } from './viewer/daemonWatch';

export {
  groupRows,
  lastPromptBefore,
  type Row,
  type Segment,
  segmentRows,
} from './transcript/rows';

const NO_ITEMS: readonly ChatItem[] = [];

/** How close to the end still counts as following along. */
const FOLLOW_SLOP_PX = 48;
/** A scroll this soon after the wheel, a key or the pointer in the view is the person's. */
const HAND_MS = 400;
/** Rows drawn at a time: a long session opens at once, and earlier rows come on request. */
const ROW_WINDOW = 150;

export interface ChatTranscriptProps {
  tabId: string;
  isRunning: boolean;
  isAwaiting: boolean;
  onShowTerminal: () => void;
}

export interface TranscriptFrameProps {
  tabId: string;
  rows: readonly Row[];
  isRunning: boolean;
  /** A running conversation is announced as it grows; a saved one is simply there to read. */
  isLive: boolean;
  onShowTerminal: () => void;
  header?: ReactNode;
  /** What opens the conversation, above its first row: drawn only once that row is. */
  preface?: ReactNode;
  footer?: ReactNode;
  /** Draws a row in its own way, `own` rows above all; undefined leaves the row to the chat. */
  renderRow?: (row: Row, isStreaming: boolean) => ReactNode | undefined;
  /** More rows come before the first one held: once every held row is drawn, asks for them. */
  hasEarlier?: boolean;
  onEarlier?: () => void;
  /** Said above the way to earlier rows when the last ask for them failed. */
  earlierNote?: string;
  /** A small panel inside a card: closer margins, and only as tall as what it holds. */
  isCompact?: boolean;
  /** What the log is called; the conversation's name by default. */
  label?: string;
}

/** The first item drawn when earlier rows were asked for, and where: it stays there as they arrive. */
interface EarlierAnchor {
  first: string | undefined;
  item: string;
  top: number;
}

function itemElement(log: HTMLElement | null, item: string): Element | null {
  for (const element of log?.querySelectorAll('[data-item-id]') ?? []) {
    if ((element.getAttribute('data-item-id') ?? '').split(' ').includes(item)) return element;
  }
  return null;
}

/**
 * Rows top to bottom, starting at the end. It follows new output unless the person scrolled up,
 * or an open find brought a match into view.
 */
export function TranscriptFrame({
  tabId,
  rows,
  isRunning,
  isLive,
  onShowTerminal,
  header,
  preface,
  footer,
  renderRow,
  hasEarlier = false,
  onEarlier,
  earlierNote,
  isCompact = false,
  label,
}: TranscriptFrameProps) {
  const { t } = useTranslation();
  const host = useHost();
  const scroller = useRef<HTMLDivElement>(null);
  const log = useRef<HTMLDivElement>(null);
  const isFollowing = useRef(true);
  const isHeld = useRef(false);
  const heightBeforeEarlier = useRef<number | null>(null);
  const earlierAnchor = useRef<EarlierAnchor | null>(null);
  const [showsJump, setShowsJump] = useState(false);
  const [rowLimit, setRowLimit] = useState(ROW_WINDOW);

  const find = useTranscriptFind(tabId, rows, scroller);
  const revealed = find?.revealed ?? null;
  // A jump to a match in a row not drawn yet draws every row down from it first.
  const [drawnFor, setDrawnFor] = useState(0);
  if (revealed && revealed.serial !== drawnFor) {
    setDrawnFor(revealed.serial);
    const index = rowIndexOf(rows).get(revealed.itemId);
    if (index !== undefined && rows.length - index > rowLimit) setRowLimit(rows.length - index);
  }

  const hiddenRows = Math.max(0, rows.length - rowLimit);
  const segments = useKeptSegments(rows, hiddenRows);
  const lastRow = rows[rows.length - 1];
  const opening = useMemo(() => openingPromptId(rows, hasEarlier), [rows, hasEarlier]);
  const { openLink, openPath } = useMessageLinks(tabId);
  const copy = useCallback((text: string) => void host.copyText(text), [host]);
  const streamingId = isRunning ? (lastRow?.id ?? null) : null;
  const rowContext = useMemo<RowContext>(
    () => ({
      tabId,
      openLink,
      openPath,
      copy,
      onShowTerminal,
      renderRow,
      streamingId,
      openingId: opening,
    }),
    [tabId, openLink, openPath, copy, onShowTerminal, renderRow, streamingId, opening],
  );

  // Shown once, what arrives at the end comes in with a short glide instead of a jump; only
  // that: rows above that grew, or a view that resized, still jump (followGlide.ts).
  const isShown = useRef(false);
  const endMark = useRef<EndMark | null>(null);
  const viewHeight = useRef(0);
  const viewWidth = useRef(0);
  // How the view stood when it was last looked at, to tell the person's scroll from the layout's.
  const contentHeight = useRef(0);
  const lastTop = useRef(0);
  const noteView = useCallback((element: HTMLElement) => {
    viewHeight.current = element.clientHeight;
    viewWidth.current = element.clientWidth;
    contentHeight.current = element.scrollHeight;
    lastTop.current = element.scrollTop;
  }, []);
  const scrollToEnd = useCallback(
    (isJump = false) => {
      const element = scroller.current;
      const rows = log.current;
      if (!element || !rows) return;
      const mark = endMark.current;
      const shift = mark?.item.isConnected ? contentTop(rows, mark.item) - mark.top : null;
      const isResize = viewHeight.current !== element.clientHeight;
      const before = element.scrollTop;
      element.scrollTop = element.scrollHeight;
      noteView(element);
      const moved = element.scrollTop - before;
      const last = lastItemOf(rows);
      endMark.current = last ? { item: last, top: contentTop(rows, last) } : null;
      if (!isShown.current) return;
      const distance = isJump ? moved : arrivedBelow({ moved, shift, isResize });
      glideDown(element.firstElementChild, distance, element.clientHeight);
    },
    [noteView],
  );
  const hand = useRef({ at: Number.NEGATIVE_INFINITY, isDown: false });
  useEffect(() => {
    isShown.current = true;
    const element = scroller.current;
    if (!element) return;
    // The person's own scrolling wins at once over a glide still under way.
    const takeOver = (event: Event) => {
      hand.current = {
        at: performance.now(),
        isDown: hand.current.isDown || event.type === 'pointerdown',
      };
      stopGlide(element.firstElementChild);
    };
    const letGo = () => {
      if (hand.current.isDown) hand.current = { at: performance.now(), isDown: false };
    };
    const events = ['wheel', 'touchstart', 'touchmove', 'pointerdown', 'keydown'] as const;
    const ends = ['pointerup', 'pointercancel'] as const;
    for (const name of events) element.addEventListener(name, takeOver, { passive: true });
    for (const name of ends) window.addEventListener(name, letGo);
    return () => {
      for (const name of events) element.removeEventListener(name, takeOver);
      for (const name of ends) window.removeEventListener(name, letGo);
    };
  }, []);
  const holdFollowing = useCallback(() => {
    isFollowing.current = false;
  }, []);
  /** Where the reader is now decides whether it follows: the latest `onScroll`. */
  const syncFollowing = useRef<() => void>(() => {});
  const isFinding = find !== null;
  // Back at the end, only the latest rows stay drawn: earlier ones come again on request.
  const settleWindow = () => {
    if (!isHeld.current && !isFinding) setRowLimit((limit) => Math.min(limit, ROW_WINDOW));
  };

  // Following stops at the first jump of a find, and starts again once the bar closes or the
  // person jumps to the latest; while output streams in, that way back stays in sight.
  useLayoutEffect(() => {
    if (revealed) isHeld.current = true;
  }, [revealed]);
  useEffect(() => {
    if (revealed && isRunning && isHeld.current) setShowsJump(true);
  }, [isRunning, revealed]);
  useEffect(() => {
    if (isFinding) return;
    isHeld.current = false;
    setShowsJump(!isFollowing.current);
    if (isFollowing.current) setRowLimit((limit) => Math.min(limit, ROW_WINDOW));
  }, [isFinding]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: new content is what moves the end.
  useLayoutEffect(() => {
    if (isFollowing.current && !isHeld.current) scrollToEnd();
  }, [rows, isRunning, scrollToEnd]);

  // Rows added above keep what the person was reading where it was; rows taken away above leave
  // a reader at the end there.
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new limit is what added them.
  useLayoutEffect(() => {
    const element = scroller.current;
    if (element && heightBeforeEarlier.current !== null) {
      element.scrollTop += element.scrollHeight - heightBeforeEarlier.current;
      heightBeforeEarlier.current = null;
    } else if (isFollowing.current && !isHeld.current) {
      scrollToEnd();
    }
  }, [rowLimit]);

  // Rows that came from asking for earlier ones keep what the person was reading where it was.
  useLayoutEffect(() => {
    const anchor = earlierAnchor.current;
    if (!anchor || rows[0]?.id === anchor.first) return;
    earlierAnchor.current = null;
    const element = itemElement(log.current, anchor.item);
    if (element && scroller.current) {
      scroller.current.scrollTop += element.getBoundingClientRect().top - anchor.top;
    }
  }, [rows]);

  const showEarlier = () => {
    if (hiddenRows > 0) {
      heightBeforeEarlier.current = scroller.current?.scrollHeight ?? null;
      setRowLimit((limit) => limit + ROW_WINDOW);
      return;
    }
    const element = log.current?.querySelector('[data-item-id]');
    const item = element?.getAttribute('data-item-id')?.split(' ')[0];
    earlierAnchor.current =
      element && item
        ? { first: rows[0]?.id, item, top: element.getBoundingClientRect().top }
        : null;
    // What arrives is drawn whole, however many rows it makes.
    setRowLimit(rows.length + ROW_WINDOW);
    onEarlier?.();
  };

  useFindHighlights(find, log, scroller);

  // The end moves when the content grows, and when the box under the view takes up more room.
  useEffect(() => {
    const element = scroller.current;
    if (!element?.firstElementChild) return;
    const observer = new ResizeObserver(() => {
      if (isFollowing.current && !isHeld.current) scrollToEnd();
      else if (!isHeld.current) syncFollowing.current();
    });
    observer.observe(element);
    observer.observe(element.firstElementChild);
    return () => observer.disconnect();
  }, [scrollToEnd]);

  const onScroll = () => {
    const element = scroller.current;
    if (!element) return;
    // Only the person's own scroll up stops following. A view or content of another size moves the
    // end away, or the engine keeps a row in place as the rest wraps anew: the observer goes on to
    // the end.
    if (isFollowing.current && !isHeld.current) {
      const isUp = element.scrollTop < lastTop.current - 1;
      const isLayout =
        element.clientHeight !== viewHeight.current ||
        element.clientWidth !== viewWidth.current ||
        element.scrollHeight !== contentHeight.current;
      const { at, isDown } = hand.current;
      const isByHand = isDown || performance.now() - at < HAND_MS;
      const isOwn = isUp && (isByHand || !isLayout);
      noteView(element);
      if (!isOwn) return;
    }
    const following =
      element.scrollHeight - element.scrollTop - element.clientHeight <= FOLLOW_SLOP_PX;
    const wasFollowing = isFollowing.current;
    isFollowing.current = following;
    setShowsJump(!following || (isHeld.current && isRunning));
    if (following && !wasFollowing) settleWindow();
  };
  syncFollowing.current = onScroll;

  return (
    <div className={styles.frame} data-compact={isCompact || undefined}>
      <div ref={scroller} className={styles.scroller} onScroll={onScroll}>
        <div className={styles.column}>
          {header}
          {earlierNote && hiddenRows === 0 && hasEarlier && (
            <div className={styles.earlierNote} role="status">
              {earlierNote}
            </div>
          )}
          {(hiddenRows > 0 || (hasEarlier && onEarlier)) && (
            <button type="button" className={styles.earlier} onClick={showEarlier}>
              {t('chat.history.showEarlier')}
            </button>
          )}
          {hiddenRows === 0 && !hasEarlier && (
            <HoldFollowingContext.Provider value={holdFollowing}>
              {preface}
            </HoldFollowingContext.Provider>
          )}
          <FindRevealContext.Provider value={revealed}>
            <div
              ref={log}
              className={styles.log}
              role="log"
              aria-live={isLive ? 'polite' : 'off'}
              aria-label={label ?? t('chat.region')}
            >
              {segments.map((segment, index) =>
                segment.kind === 'turn' ? (
                  <TurnView
                    key={segment.key}
                    segment={segment}
                    isOpen={isRunning && index === segments.length - 1 && !segment.summary}
                    context={rowContext}
                  />
                ) : (
                  <DrawnRow key={segment.row.id} row={segment.row} context={rowContext} />
                ),
              )}
            </div>
          </FindRevealContext.Provider>
          {footer}
        </div>
      </div>
      {showsJump && (
        <button
          type="button"
          className={styles.jump}
          onClick={() => {
            isFollowing.current = true;
            isHeld.current = false;
            setShowsJump(false);
            settleWindow();
            scrollToEnd(true);
          }}
        >
          <ArrowDown {...ICON_SM} />
          {t('chat.jumpToLatest')}
        </button>
      )}
    </div>
  );
}

/** The running conversation, with its task list and what it is doing now under the rows. */
export function ChatTranscript({
  tabId,
  isRunning,
  isAwaiting,
  onShowTerminal,
}: ChatTranscriptProps) {
  const turnStartedAt = useChatStore((state) => state.chats[tabId]?.turnStartedAt ?? null);
  const tokens = useChatStore((state) => {
    const chat = state.chats[tabId];
    return chat ? chat.turnTokens + Math.round(chat.streamChars / 4) : 0;
  });
  const items = useChatStore((state) => state.chats[tabId]?.items ?? NO_ITEMS);
  const rows = useKeptRows(items);
  const lastRow = rows[rows.length - 1];
  // On the daemon's engine older items come a page at a time, as the person asks for them.
  const hasEarlier = useChatStore(
    (state) => (state.viewers[tabId]?.viewer.earlier ?? null) !== null,
  );
  const isEarlierFailed = useChatStore(
    (state) => state.viewers[tabId]?.viewer.isEarlierFailed === true,
  );
  const { t } = useTranslation();
  const isStepShown =
    lastRow?.kind === 'crewCard'
      ? lastRow.tool.state === 'running'
      : (lastRow?.kind === 'tools' || lastRow?.kind === 'tasks' || lastRow?.kind === 'crewSteps') &&
        lastRow.tools.some((tool) => tool.state === 'running');

  return (
    <TranscriptFrame
      tabId={tabId}
      rows={rows}
      isRunning={isRunning}
      isLive
      onShowTerminal={onShowTerminal}
      hasEarlier={hasEarlier}
      onEarlier={hasEarlier ? () => showEarlier(tabId) : undefined}
      earlierNote={isEarlierFailed ? t('chat.history.resumeFailed') : undefined}
      preface={
        <>
          <PluginChatNote tabId={tabId} />
          <CompanyAnnouncement tabId={tabId} level={3} className={styles.announcement} />
        </>
      }
      footer={
        <>
          {/* Right under the turn: when it ends, the turn's line takes this very space. */}
          {isRunning && (
            <StatusLine
              startedAt={turnStartedAt}
              tokens={tokens}
              isAwaiting={isAwaiting}
              isHidden={isStepShown && !isAwaiting}
            />
          )}
          <PlanCard tabId={tabId} />
        </>
      }
    />
  );
}
