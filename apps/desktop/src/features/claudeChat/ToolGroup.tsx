import { useMemo } from 'react';
import type { ToolItem } from './chatModel';
import { useTaskTitles } from './crew/crewCalls';
import { RefusedLine } from './runs/RefusedLine';
import { StretchLine } from './runs/StretchLine';
import { type JobNames, splitStretches, type ToolEntry } from './runs/stretches';
import { ThinkingRow } from './ThinkingRow';
import styles from './ToolGroup.module.css';
import { isAllRefused } from './toolActivity';

export type { ToolEntry } from './runs/stretches';
export { ToolRow } from './tools/ToolRow';

/**
 * Tool calls next to each other: more of the same shares one line, and what deletes, publishes,
 * stops something or cannot be told keeps its own (`runs/`).
 */
export function ToolGroup({
  entries,
  tools,
  jobs,
  isLive = false,
}: {
  entries: readonly ToolEntry[];
  /** The calls among `entries`, as the transcript gathered them. */
  tools: readonly ToolItem[];
  /** Background commands started earlier in the conversation that these calls ask after. */
  jobs?: JobNames;
  /** The last row of a turn that still runs. */
  isLive?: boolean;
}) {
  const parts = useMemo(() => splitStretches(entries, jobs), [entries, jobs]);
  const titleOf = useTaskTitles(tools);
  return (
    <div className={styles.run}>
      {parts.map((part, at) => {
        if (part.kind === 'thinking') {
          return (
            <div key={part.id} className={styles.part}>
              <ThinkingRow itemId={part.entry.id} text={part.entry.text} />
            </div>
          );
        }
        if (isAllRefused(part.tools)) return <RefusedLine key={part.id} stretch={part} />;
        return (
          <StretchLine
            key={part.id}
            stretch={part}
            isLive={isLive && at === parts.length - 1}
            titleOf={titleOf}
          />
        );
      })}
    </div>
  );
}
