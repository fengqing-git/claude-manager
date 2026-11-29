import { useId, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { ToolChild } from '../chatModel';
import { FindScopeContext, useOpenOnFind } from '../find/findReveal';
import { DotsSpinner } from '../kit/DotsSpinner';
import { ICON_SM } from '../kit/icons';
import { isRefused } from '../toolActivity';
import { CallMeta } from './CallMeta';
import { toolFileDiff } from './diffModel';
import { RefusedMark } from './Refusal';
import { RowHead } from './RowHead';
import { PlainBody, ToolBody } from './ToolBody';
import styles from './ToolRow.module.css';
import { toolIcon } from './toolIcon';

/** One call: its line, and under it what it changed or gave back. */
export function ToolRow({
  item,
  title,
  isCompact = false,
  isInitiallyOpen,
  isExplained = false,
}: {
  item: ToolChild;
  title: string;
  isCompact?: boolean;
  isInitiallyOpen?: boolean;
  /** The line above already says why this call was refused. */
  isExplained?: boolean;
}) {
  const { t } = useTranslation();
  // Closed until pressed, failures too: a long session full of open outputs is slow to draw.
  const [isOpen, setIsOpen] = useState(isInitiallyOpen ?? false);
  useOpenOnFind(() => setIsOpen(true), item.id);
  const head = useId();
  const panel = useId();
  const diff = useMemo(() => toolFileDiff(item), [item]);
  const isRefusal = isRefused(item);
  const Icon = toolIcon(item.tool);
  const spinner = item.state === 'running' && <DotsSpinner isSmall label={t('chat.toolRunning')} />;
  return (
    <div className={styles.row} data-item-id={item.id} data-compact={isCompact || undefined}>
      <RowHead
        id={head}
        isCompact={isCompact}
        icon={isCompact ? spinner || undefined : spinner || <Icon {...ICON_SM} />}
        title={title}
        isOpen={isOpen}
        controls={panel}
        onToggle={() => setIsOpen(!isOpen)}
        meta={
          isCompact ? (
            <>
              {item.state === 'error' && !isRefusal && (
                <span className={styles.failed}>{t('chat.toolFailed')}</span>
              )}
              {/* Open, the row says why right under its head. */}
              {isRefusal && !isOpen && !isExplained && <RefusedMark />}
              {item.state === 'stopped' && <span>{t('chat.toolStopped')}</span>}
            </>
          ) : (
            <CallMeta
              item={item}
              stats={diff?.stats ?? null}
              isReasonShown={isOpen || isExplained}
            />
          )
        }
      />
      {isOpen && (
        <div id={panel} className={styles.panel}>
          <FindScopeContext.Provider value={[item.id]}>
            {isCompact ? (
              <PlainBody item={item} diff={diff} />
            ) : (
              <ToolBody item={item} diff={diff} isExplained={isExplained} labelledBy={head} />
            )}
          </FindScopeContext.Provider>
        </div>
      )}
    </div>
  );
}
