import { useId, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { TitleOfTask } from '../crew/crewWords';
import { FindScopeContext, useOpenOnFind } from '../find/findReveal';
import { DotsSpinner } from '../kit/DotsSpinner';
import { ICON_SM } from '../kit/icons';
import { useSwitchTitle } from '../subSession/useSwitchTitle';
import { ThinkingRow } from '../ThinkingRow';
import { isRefused } from '../toolActivity';
import { CallMeta } from '../tools/CallMeta';
import { toolFileDiff } from '../tools/diffModel';
import { isOnHost } from '../tools/hostCommand';
import { ToolBody } from '../tools/ToolBody';
import { useNow } from '../useNow';
import { unsaidCommand } from './commandWords';
import { type AskedCall, StretchCalls } from './StretchCalls';
import { StretchHead } from './StretchHead';
import styles from './StretchLine.module.css';
import { StretchNumbers } from './StretchNumbers';
import { isJobGoing, type Stretch } from './stretches';
import { stretchIcon } from './stretchIcon';
import { callTitle, singleDetail, stretchDetail, stretchStats, stretchTitle } from './stretchWords';
import { useLinger } from './useLinger';

/** Calls come fast: a line of several does not stop and start again between two of them. */
const LINGER_MS = 700;

/**
 * Calls of the same kind next to each other in one line: what they did, what came of it, how often
 * and how long, and every failure. It opens to the calls, each opening to its output; a single
 * call opens straight to its own.
 */
export function StretchLine({
  stretch,
  isLive,
  titleOf,
}: {
  stretch: Stretch;
  /** The last line of a turn that still runs: what it follows in the background goes on. */
  isLive: boolean;
  titleOf: TitleOfTask;
}) {
  const { t } = useTranslation();
  const { tools, entries, kinds, family } = stretch;
  const [isOpen, setIsOpen] = useState(false);
  const [asked, setAsked] = useState<AskedCall | null>(null);
  /** The call that was read while it was the only one: it stays open as others join it. */
  const [readAlone, setReadAlone] = useState<string | null>(null);
  const head = useId();
  const panel = useId();
  const ids = useMemo(() => entries.map((entry) => entry.id), [entries]);
  const single = tools.length === 1 ? (tools[0] ?? null) : null;
  useOpenOnFind(() => {
    setIsOpen(true);
    setReadAlone(single?.id ?? null);
  }, ids);

  const [kind] = kinds;
  const isFollowed = family === 'follow';
  const isGoing = tools.some((tool) => tool.state === 'running') || (isLive && isJobGoing(stretch));
  const isHeld = useLinger(isGoing, LINGER_MS);
  const isActive = isGoing || (isHeld && isLive && tools.length > 1);
  const now = useNow(isGoing);
  const diff = useMemo(() => (single ? toolFileDiff(single) : null), [single]);
  const stats = useMemo(() => (single ? null : stretchStats(stretch)), [single, stretch]);

  const switched = useSwitchTitle(single);
  const title =
    switched?.title ??
    (single && kind && !isFollowed
      ? callTitle(single, kind, t, titleOf, stretch.jobs)
      : stretchTitle(stretch, t, titleOf, isActive));
  const detail =
    single && !isFollowed
      ? singleDetail(stretch, title, t, titleOf)
      : stretchDetail(stretch, t, titleOf);
  const unsaid = single ? unsaidCommand(single) : null;
  const isWholeBelow = single !== null && (isFollowed || isOnHost(single) || unsaid !== null);
  const Icon = stretchIcon(stretch);
  const isDelete = kind?.family === 'alone' && kind.reason === 'delete';
  const toggle = () => {
    setIsOpen(!isOpen);
    setAsked(null);
    setReadAlone(isOpen ? null : (single?.id ?? null));
  };
  const openCall = (id: string) => {
    setAsked((was) => ({ id, serial: (was?.serial ?? 0) + 1 }));
    setIsOpen(true);
  };

  return (
    <div className={styles.part} data-item-id={ids.join(' ')}>
      <StretchHead
        id={head}
        icon={
          isActive ? <DotsSpinner isSmall label={t('chat.toolRunning')} /> : <Icon {...ICON_SM} />
        }
        tone={isDelete ? 'bad' : undefined}
        title={title}
        tail={switched?.tail}
        detail={detail}
        unsaid={unsaid}
        note={tools.some(isRefused) ? t('chat.worktree.row.blocked') : undefined}
        isOpen={isOpen}
        isSaidBelow={isOpen && isWholeBelow}
        controls={panel}
        onToggle={toggle}
      >
        {single && !isFollowed ? (
          <CallMeta item={single} stats={diff?.stats ?? null} isReasonShown={isOpen} />
        ) : (
          <StretchNumbers
            stretch={stretch}
            stats={stats}
            now={now}
            isGoing={isGoing}
            isActive={isActive}
            asked={asked?.id ?? null}
            controls={panel}
            onOpen={openCall}
          />
        )}
      </StretchHead>
      {isOpen && (
        <div id={panel} className={styles.panel}>
          {single ? (
            <>
              <FindScopeContext.Provider value={[single.id]}>
                <ToolBody
                  item={single}
                  diff={diff}
                  isExplained={false}
                  isPartAbove={isFollowed}
                  labelledBy={head}
                />
              </FindScopeContext.Provider>
              {entries.map(
                (entry) =>
                  entry.kind === 'thinking' && (
                    <ThinkingRow key={entry.id} itemId={entry.id} text={entry.text} />
                  ),
              )}
            </>
          ) : (
            <StretchCalls stretch={stretch} asked={asked} readAlone={readAlone} titleOf={titleOf} />
          )}
        </div>
      )}
    </div>
  );
}
