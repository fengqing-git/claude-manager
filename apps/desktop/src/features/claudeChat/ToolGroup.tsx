import { Info } from 'lucide-react';
import { type ReactNode, useId, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { ToolItem } from './chatModel';
import { isCrewCall } from './crew/isCrewCall';
import { FindScopeContext, useOpenOnFind } from './find/findReveal';
import { formatElapsed } from './format';
import { DotsSpinner } from './kit/DotsSpinner';
import { ICON_SM } from './kit/icons';
import { ThinkingRow } from './ThinkingRow';
import styles from './ToolGroup.module.css';
import { isRefused, summarizeTools, toolTitle } from './toolActivity';
import { CallMeta } from './tools/CallMeta';
import { toolFileDiff } from './tools/diffModel';
import { RefusedMark } from './tools/Refusal';
import { RowHead } from './tools/RowHead';
import { ToolBody } from './tools/ToolBody';
import { ToolRow } from './tools/ToolRow';
import { groupIcon, toolIcon } from './tools/toolIcon';
import { type RunPart, splitRun, type ToolEntry } from './tools/toolRuns';
import { useNow } from './useNow';

export { ToolRow } from './tools/ToolRow';
export type { ToolEntry } from './tools/toolRuns';

type Shared = Extract<RunPart, { kind: 'group' }>;

const isRunning = (tool: ToolItem) => tool.state === 'running';

/**
 * Calls that share a line: those that only look, or those the worktree's isolation refused. A
 * single one reads as its own line and opens straight to what it gave back; several open to
 * their list, each call opening to its own.
 */
function SharedLine({ part }: { part: Shared }) {
  const { t } = useTranslation();
  const [isOpen, setIsOpen] = useState(false);
  const head = useId();
  const panel = useId();
  const { tools, entries, isExplained } = part;
  const single = tools.length === 1 ? (tools[0] ?? null) : null;
  const step = tools.findLast(isRunning) ?? null;
  // Crew calls keep no clock of their own: their tasks' rows say how long the work takes.
  const isCrew = tools.every((tool) => isCrewCall(tool.tool));
  const since = step && !single && !isCrew ? tools.find(isRunning)?.startedAt : undefined;
  const now = useNow(since !== undefined);
  const singleDiff = useMemo(() => (single ? toolFileDiff(single) : null), [single]);
  const ids = useMemo(() => entries.map((entry) => entry.id), [entries]);
  useOpenOnFind(() => setIsOpen(true), ids);

  let title: string;
  if (isExplained) title = summarizeTools(tools, t);
  else if (single) title = toolTitle(single, isRunning(single), t);
  else title = step ? toolTitle(step, true, t) : summarizeTools(tools, t);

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
                    title={toolTitle(entry, isRunning(entry), t)}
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
 * shows what it printed, an edit what it changed), calls that only look sharing one line.
 */
export function ToolGroup({
  entries,
}: {
  entries: readonly ToolEntry[];
  /** The calls among `entries`, as the transcript gathered them. */
  tools: readonly ToolItem[];
}) {
  const { t } = useTranslation();
  const parts = useMemo(() => splitRun(entries), [entries]);
  return (
    <div className={styles.run}>
      {parts.map((part) => {
        if (part.kind === 'group') {
          return <SharedLine key={part.id} part={part} />;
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
            <ToolRow item={part.tool} title={toolTitle(part.tool, isRunning(part.tool), t)} />
          </div>
        );
      })}
    </div>
  );
}
