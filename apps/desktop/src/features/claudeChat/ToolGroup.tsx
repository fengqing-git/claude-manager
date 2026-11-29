import { Info } from 'lucide-react';
import { type ReactNode, useId, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { ToolChild, ToolItem } from './chatModel';
import { FindScopeContext, useOpenOnFind } from './find/findReveal';
import { formatElapsed } from './format';
import { DotsSpinner } from './kit/DotsSpinner';
import { ICON_SM } from './kit/icons';
import { ThinkingRow } from './ThinkingRow';
import styles from './ToolGroup.module.css';
import { teamToolOf } from './team/teamTools';
import { isRefused, summarizeTools, toolTitle } from './toolActivity';
import { CallMeta } from './tools/CallMeta';
import { toolFileDiff } from './tools/diffModel';
import { RefusedMark } from './tools/Refusal';
import { RowHead } from './tools/RowHead';
import { ToolBody } from './tools/ToolBody';
import { ToolRow } from './tools/ToolRow';
import { groupIcon, toolIcon } from './tools/toolIcon';
import { oneLine, type RunPart, splitRun, type ToolEntry } from './tools/toolRuns';
import { useNow } from './useNow';

export { ToolRow } from './tools/ToolRow';
export type { ToolEntry } from './tools/toolRuns';

type Shared = Extract<RunPart, { kind: 'group' }>;

/** How a call is named on its line; live is what runs now. */
type TitleOf = (item: ToolChild, isLive: boolean) => string;

interface Naming {
  /** Names each call in place of the usual words, as team steps do with helper names. */
  titleOf?: TitleOf;
  /** The closed line of several calls in place of the usual count of them. */
  summary?: string;
}

const isRunning = (tool: ToolItem) => tool.state === 'running';

/**
 * Calls that share a line: those that only look, or those the worktree's isolation refused. A
 * single one reads as its own line and opens straight to what it gave back; several open to
 * their list, each call opening to its own.
 */
function SharedLine({ part, name, summary }: { part: Shared; name: TitleOf; summary?: string }) {
  const { t } = useTranslation();
  const [isOpen, setIsOpen] = useState(false);
  const head = useId();
  const panel = useId();
  const { tools, entries, isExplained } = part;
  const single = tools.length === 1 ? (tools[0] ?? null) : null;
  const step = tools.findLast(isRunning) ?? null;
  // Team calls keep no clock of their own: their task cards say how long the work takes.
  const isTeam = tools.every((tool) => teamToolOf(tool.tool) !== null);
  const since = step && !single && !isTeam ? tools.find(isRunning)?.startedAt : undefined;
  const now = useNow(since !== undefined);
  const singleDiff = useMemo(() => (single ? toolFileDiff(single) : null), [single]);
  const ids = useMemo(() => entries.map((entry) => entry.id), [entries]);
  useOpenOnFind(() => setIsOpen(true), ids);

  let title: string;
  if (isExplained) title = summarizeTools(tools, t);
  else if (single) title = name(single, isRunning(single));
  else title = step ? name(step, true) : (summary ?? summarizeTools(tools, t));

  let icon: ReactNode;
  if (isExplained) icon = <Info {...ICON_SM} />;
  else if (step) icon = <DotsSpinner isSmall label={t('chat.toolRunning')} />;
  else {
    const Icon = single ? toolIcon(single.tool) : groupIcon(tools);
    icon = <Icon {...ICON_SM} />;
  }

  let meta: ReactNode = null;
  if (single && !isExplained) {
    meta = <CallMeta item={single} stats={null} isReasonShown={isOpen} />;
  } else if (!single) {
    meta = (
      <>
        {!isExplained && tools.some(isRefused) && <RefusedMark />}
        {since !== undefined && <span>{formatElapsed(now - since)}</span>}
      </>
    );
  }

  const thinking = entries.filter((entry) => entry.kind === 'thinking');
  return (
    <div className={styles.part} data-item-id={ids.join(' ')}>
      <RowHead
        id={head}
        icon={icon}
        title={title}
        meta={meta}
        isOpen={isOpen}
        controls={panel}
        onToggle={() => setIsOpen((open) => !open)}
        isExplained={isExplained}
      />
      {isOpen && (
        <div id={panel} className={styles.panel}>
          {single ? (
            <>
              <FindScopeContext.Provider value={[single.id]}>
                <ToolBody
                  item={single}
                  diff={singleDiff}
                  isExplained={isExplained}
                  labelledBy={head}
                />
              </FindScopeContext.Provider>
              {thinking.map((entry) => (
                <ThinkingRow key={entry.id} itemId={entry.id} text={entry.text} />
              ))}
            </>
          ) : (
            <div className={styles.calls}>
              {entries.map((entry) =>
                entry.kind === 'thinking' ? (
                  <ThinkingRow key={entry.id} itemId={entry.id} text={entry.text} />
                ) : (
                  <ToolRow
                    key={entry.id}
                    item={entry}
                    title={name(entry, isRunning(entry))}
                    isExplained={isExplained}
                  />
                ),
              )}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

/**
 * Tool calls next to each other: each call that does something on a line of its own (a command
 * shows what it printed, an edit what it changed), calls that only look sharing one line. Given
 * a `summary`, every call shares the one line it closes to.
 */
export function ToolGroup({
  entries,
  titleOf,
  summary,
}: {
  entries: readonly ToolEntry[];
  /** The calls among `entries`, as the transcript gathered them. */
  tools: readonly ToolItem[];
} & Naming) {
  const { t } = useTranslation();
  const isOneLine = summary !== undefined;
  const parts = useMemo(
    () => (isOneLine ? [oneLine(entries)] : splitRun(entries)),
    [isOneLine, entries],
  );
  const name: TitleOf = titleOf ?? ((item, isLive) => toolTitle(item, isLive, t));
  return (
    <div className={styles.run}>
      {parts.map((part) => {
        if (part.kind === 'group') {
          return <SharedLine key={part.id} part={part} name={name} summary={summary} />;
        }
        if (part.kind === 'thinking') {
          return (
            <div key={part.id} className={styles.part}>
              <ThinkingRow itemId={part.entry.id} text={part.entry.text} />
            </div>
          );
        }
        return (
          <div key={part.id} className={styles.part}>
            <ToolRow item={part.tool} title={name(part.tool, isRunning(part.tool))} />
          </div>
        );
      })}
    </div>
  );
}
