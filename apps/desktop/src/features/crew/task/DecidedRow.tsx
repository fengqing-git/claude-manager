import { ChevronRight, ShieldCheck, ShieldX } from 'lucide-react';
import { type ReactNode, useId, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useOpenOnFind } from '@/features/claudeChat/find/findReveal';
import { useHost } from '@/ipc/DaemonProvider';
import { Collapse } from '@/lib/motion/Collapse';
import { AS_WRITTEN } from '@/ui/asWritten';
import { CommandPieces } from '@/ui/CommandPieces';
import { CopyButton } from '@/ui/CopyButton';
import { classNames } from '@/ui/classNames';
import { commandParts } from '@/ui/commandText';
import styles from './DecidedRow.module.css';
import type { Decided } from './decided';

/**
 * What came of a command the member asked to run: one quiet line that says who decided what. The
 * whole command is a press away, with what whoever decided added.
 */
export function DecidedRow({
  id,
  decided,
  children,
}: {
  /** Left out inside a row that holds several messages. */
  id?: string | undefined;
  decided: Decided;
  /** Under the line, such as how far it got. */
  children?: ReactNode;
}) {
  const { t } = useTranslation();
  const host = useHost();
  const panel = useId();
  const [isOpen, setIsOpen] = useState(false);
  useOpenOnFind(() => setIsOpen(true), id);
  const { said, command, holds, note } = decided;
  const parts = useMemo(() => commandParts(command), [command]);
  const isApproved = said !== 'youDeclined' && said !== 'pilotDeclined';
  const Icon = isApproved ? ShieldCheck : ShieldX;
  const line = (
    <>
      <Icon size={14} strokeWidth={1.8} aria-hidden="true" />
      {t(`crewTask.decided.${said}`)}
    </>
  );
  if (command === '') {
    return (
      <div className={styles.decided} data-item-id={id}>
        <p className={styles.line}>{line}</p>
        {children}
      </div>
    );
  }
  return (
    <div className={styles.decided} data-item-id={id}>
      <button
        type="button"
        className={styles.line}
        aria-expanded={isOpen}
        aria-controls={panel}
        onClick={() => setIsOpen(!isOpen)}
      >
        {line}
        <ChevronRight
          size={13}
          strokeWidth={2}
          className={styles.chevron}
          data-open={isOpen || undefined}
          aria-hidden="true"
        />
      </button>
      <div id={panel} className={styles.panel}>
        <Collapse isOpen={isOpen}>
          <div className={styles.body}>
            <div className={styles.well}>
              <pre className={classNames(styles.command, AS_WRITTEN)}>
                <CommandPieces parts={parts} hidden={styles.hidden} />
              </pre>
              <CopyButton
                className={styles.copy}
                size="small"
                label={t('crewTask.approval.copy')}
                confirmsInTooltip
                onCopy={() => host.copyText(command)}
              />
            </div>
            {holds && <p className={styles.holds}>{t(`crewTask.decided.holds.${holds}`)}</p>}
            {note && (
              <div className={styles.note}>
                <span className={styles.label}>{t('crewTask.decided.note')}</span>
                <p className={styles.words}>{note}</p>
              </div>
            )}
          </div>
        </Collapse>
      </div>
      {children}
    </div>
  );
}
