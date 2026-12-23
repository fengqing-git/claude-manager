import { Info } from 'lucide-react';
import { useId, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { FindScopeContext, useOpenOnFind } from '../find/findReveal';
import { ICON_SM } from '../kit/icons';
import { ThinkingRow } from '../ThinkingRow';
import { toolTitle } from '../toolActivity';
import { toolFileDiff } from '../tools/diffModel';
import { RowHead } from '../tools/RowHead';
import { ToolBody } from '../tools/ToolBody';
import { ToolRow } from '../tools/ToolRow';
import styles from './StretchLine.module.css';
import type { Stretch } from './stretches';

/**
 * Calls the worktree's isolation refused, in one line that says why: they did nothing, and did not
 * fail. A single one opens straight to the CLI's own words, several to their list.
 */
export function RefusedLine({ stretch }: { stretch: Stretch }) {
  const { t } = useTranslation();
  const { tools, entries } = stretch;
  const [isOpen, setIsOpen] = useState(false);
  const head = useId();
  const panel = useId();
  const single = tools.length === 1 ? (tools[0] ?? null) : null;
  const diff = useMemo(() => (single ? toolFileDiff(single) : null), [single]);
  const ids = useMemo(() => entries.map((entry) => entry.id), [entries]);
  useOpenOnFind(() => setIsOpen(true), ids);
  const thinkingOf = (entry: Stretch['entries'][number]) =>
    entry.kind === 'thinking' && <ThinkingRow key={entry.id} itemId={entry.id} text={entry.text} />;
  return (
    <div className={styles.part} data-item-id={ids.join(' ')}>
      <RowHead
        id={head}
        icon={<Info {...ICON_SM} />}
        title={t('chat.worktree.row.blocked')}
        isOpen={isOpen}
        controls={panel}
        onToggle={() => setIsOpen((open) => !open)}
        isExplained
      />
      {isOpen && (
        <div id={panel} className={styles.panel}>
          {single ? (
            <>
              <FindScopeContext.Provider value={[single.id]}>
                <ToolBody item={single} diff={diff} isExplained labelledBy={head} />
              </FindScopeContext.Provider>
              {entries.map(thinkingOf)}
            </>
          ) : (
            <div className={styles.calls}>
              {entries.map((entry) =>
                entry.kind === 'thinking' ? (
                  thinkingOf(entry)
                ) : (
                  <ToolRow
                    key={entry.id}
                    item={entry}
                    title={toolTitle(entry, false, t)}
                    isExplained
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
