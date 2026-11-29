import { Pencil, X } from 'lucide-react';
import { type ReactNode, useId, useLayoutEffect, useRef, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { TeamCheckDef } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import { DEFAULT_CHECK_ID, placeOf } from '../settings/projects/checkListModel';
import styles from './CheckList.module.css';
import { CheckSentence, type CheckSettings } from './CheckListPicks';
import fileStyles from './TeamFile.module.css';

/**
 * A command in monospace, one line until it is opened: 「顯示全部」 shows it whole, lines and all,
 * when it runs past its line or has several.
 */
function CommandText({ command }: { command: string }) {
  const { t } = useTranslation();
  const id = useId();
  const text = useRef<HTMLElement>(null);
  const [isOpen, setOpen] = useState(false);
  const [isClipped, setClipped] = useState(false);
  useLayoutEffect(() => {
    const element = text.current;
    if (!element || isOpen) return;
    // Measured again when the command changes as well as when its width does.
    const measure = () => {
      setClipped(
        command !== '' &&
          (element.scrollHeight > element.clientHeight + 1 ||
            element.scrollWidth > element.clientWidth + 1),
      );
    };
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [isOpen, command]);
  const canOpen = isOpen || isClipped || command.includes('\n');
  return (
    <div className={styles.command} data-open={isOpen || undefined}>
      <code
        ref={text}
        id={id}
        className={styles.commandText}
        title={isOpen || !canOpen ? undefined : command}
      >
        {command}
      </code>
      {canOpen && (
        <Button
          className={classNames(fileStyles.textButton, styles.more)}
          aria-expanded={isOpen}
          aria-controls={id}
          onPress={() => setOpen((open) => !open)}
        >
          {isOpen
            ? t('teamsSettings.file.checkList.showLess')
            : t('teamsSettings.file.checkList.showAll')}
        </Button>
      )}
    </div>
  );
}

/**
 * One check of the list: its grip, name and id, the command, and the sentence of when, where and
 * how long, whose picks save at once. A refused save says why under it.
 */
export function CheckListRow({
  check,
  grip,
  isBusy,
  isLifted,
  problem,
  onChange,
  onEdit,
  onRemove,
}: {
  check: TeamCheckDef;
  grip: ReactNode;
  /** Another edit is open, or a row is being moved: its own buttons wait. */
  isBusy: boolean;
  isLifted: boolean;
  problem: string | null;
  onChange: (change: Partial<CheckSettings>) => void;
  onEdit: () => void;
  onRemove: () => void;
}) {
  const { t } = useTranslation();
  const key = 'teamsSettings.file.checkList';
  const name = check.name ?? check.id;
  return (
    <div
      className={styles.card}
      data-lifted={isLifted || undefined}
      data-refused={problem ? '' : undefined}
    >
      {grip}
      <div className={styles.main}>
        <div className={styles.head}>
          <span className={styles.names}>
            {check.name ? (
              <>
                <span className={styles.name} title={check.name}>
                  {check.name}
                </span>
                <code className={styles.id}>{check.id}</code>
              </>
            ) : (
              <code className={styles.name} data-id="">
                {check.id}
              </code>
            )}
            {check.id === DEFAULT_CHECK_ID && (
              <span className={classNames(fileStyles.badge, styles.badge)}>
                {t(`${key}.original`)}
              </span>
            )}
          </span>
          <span className={styles.actions}>
            <Button
              className={fileStyles.iconButton}
              data-check-edit={check.id}
              isDisabled={isBusy}
              aria-label={t(`${key}.edit`, { name })}
              onPress={onEdit}
            >
              <Pencil aria-hidden="true" />
            </Button>
            <Button
              className={fileStyles.iconButton}
              isDisabled={isBusy}
              aria-label={t(`${key}.remove`, { name })}
              onPress={onRemove}
            >
              <X aria-hidden="true" />
            </Button>
          </span>
        </div>
        <CommandText command={check.command} />
        <CheckSentence
          name={name}
          value={{
            when: check.when,
            place: placeOf(check),
            timeoutMinutes: check.timeoutMinutes,
          }}
          onChange={onChange}
        />
        {problem && (
          <p className={classNames(fileStyles.danger, styles.problem)} role="alert">
            {problem}
          </p>
        )}
      </div>
    </div>
  );
}
