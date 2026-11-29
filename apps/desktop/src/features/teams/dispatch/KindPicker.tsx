import { Plus } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { Button, type ButtonProps, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { WorkKind } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import { announce } from '@/ui/LiveRegion';
import { PlainItem, PlainMenu, PlainSeparator } from '../lineup/PlainMenu';
import { useArrivals } from '../motion/useArrivals';
import { useFlip } from '../motion/useFlip';
import { WORK_KINDS } from './defaults';
import styles from './KindPicker.module.css';
import { kindHint, kindName } from './words';

/** `list` with the kind at `from` put at `to`. */
export function movedKind(list: readonly WorkKind[], from: number, to: number): WorkKind[] {
  const next = [...list];
  const [kind] = next.splice(from, 1);
  if (kind === undefined) return next;
  next.splice(Math.min(Math.max(to, 0), next.length), 0, kind);
  return next;
}

/**
 * Kinds of work in an order: the chosen ones as chips, first first, then 「加入」 for the rest.
 * A chip's menu moves it or takes it out; with the keyboard, Option and an arrow move it and
 * Delete takes it out. `marksMain` names the first chip the main one, as a role's is.
 */
export function KindPicker({
  label,
  value,
  onChange,
  marksMain = false,
  isDisabled = false,
  className,
}: {
  /** What is being picked, for a screen reader: 「Codex 擅長的工作」. */
  label: string;
  value: readonly WorkKind[];
  onChange: (kinds: WorkKind[]) => void;
  marksMain?: boolean;
  isDisabled?: boolean;
  className?: string;
}) {
  const { t } = useTranslation();
  const chips = useRef<HTMLOListElement>(null);
  const hintId = useId();
  const [focusKind, setFocusKind] = useState<WorkKind | null>(null);
  // A chip moved by the keyboard is put back in the page: it keeps the focus where it lands.
  useEffect(() => {
    if (focusKind === null) return;
    chips.current?.querySelector<HTMLElement>(`[data-kind="${focusKind}"]`)?.focus();
    setFocusKind(null);
  }, [focusKind]);

  // Chips that join pop in; the others glide to their new places, as 陣容's cards do.
  const isNew = useArrivals(value);
  useFlip(chips, value.join('\n'), 'chip');
  const total = value.length;
  const move = (kind: WorkKind, to: number, keepFocus = false) => {
    const from = value.indexOf(kind);
    if (from < 0 || to < 0 || to >= total || to === from) return;
    onChange(movedKind(value, from, to));
    announce(t('teamsDispatch.picker.moved', { kind: kindName(kind, t), position: to + 1 }));
    if (keepFocus) setFocusKind(kind);
  };
  const remove = (kind: WorkKind) => {
    const at = value.indexOf(kind);
    onChange(value.filter((one) => one !== kind));
    announce(t('teamsDispatch.picker.removed', { kind: kindName(kind, t) }));
    const next = value[at + 1] ?? value[at - 1];
    if (next && next !== kind) setFocusKind(next);
  };
  const toggle = (kinds: readonly WorkKind[]) => {
    // New ones join at the end, in the order of the list; the others keep their places.
    const kept = value.filter((kind) => kinds.includes(kind));
    const added = WORK_KINDS.filter((kind) => kinds.includes(kind) && !value.includes(kind));
    onChange([...kept, ...added]);
    for (const kind of added)
      announce(t('teamsDispatch.picker.added', { kind: kindName(kind, t) }));
  };
  const keys =
    (kind: WorkKind, index: number): ButtonProps['onKeyDown'] =>
    (event) => {
      if (event.altKey && event.key === 'ArrowLeft') {
        event.preventDefault();
        move(kind, index - 1, true);
      } else if (event.altKey && event.key === 'ArrowRight') {
        event.preventDefault();
        move(kind, index + 1, true);
      } else if (event.key === 'Delete' || event.key === 'Backspace') {
        event.preventDefault();
        remove(kind);
      }
    };

  return (
    // biome-ignore lint/a11y/useSemanticElements: a group of chips and a button, not a form field set.
    <div
      className={classNames(styles.picker, className)}
      role="group"
      aria-label={label}
      data-disabled={isDisabled || undefined}
    >
      {total > 0 ? (
        <ol ref={chips} className={styles.chips}>
          {value.map((kind, index) => {
            const isMain = marksMain && index === 0;
            const name = kindName(kind, t);
            return (
              <li
                key={kind}
                className={styles.item}
                data-chip={kind}
                data-arrived={isNew(kind) || undefined}
              >
                <MenuTrigger>
                  <Button
                    className={styles.chip}
                    data-kind={kind}
                    data-main={isMain || undefined}
                    isDisabled={isDisabled}
                    aria-label={
                      isMain
                        ? t('teamsDispatch.picker.chipMain', { kind: name })
                        : t('teamsDispatch.picker.chip', {
                            kind: name,
                            position: index + 1,
                            total,
                          })
                    }
                    aria-describedby={hintId}
                    onKeyDown={keys(kind, index)}
                  >
                    {!marksMain && total > 1 && (
                      <span className={styles.order} aria-hidden="true">
                        {index + 1}
                      </span>
                    )}
                    <span className={styles.name}>{name}</span>
                    {isMain && (
                      <span className={styles.main} aria-hidden="true">
                        {t('teamsDispatch.picker.main')}
                      </span>
                    )}
                  </Button>
                  <PlainMenu
                    aria-label={name}
                    onAction={(key) => {
                      if (key === 'first') move(kind, 0);
                      else if (key === 'earlier') move(kind, index - 1);
                      else if (key === 'later') move(kind, index + 1);
                      else if (key === 'remove') remove(kind);
                    }}
                  >
                    {index > 0 && (
                      <PlainItem id="first">
                        {marksMain
                          ? t('teamsDispatch.picker.makeMain')
                          : t('teamsDispatch.picker.makeFirst')}
                      </PlainItem>
                    )}
                    {index > 0 && (
                      <PlainItem id="earlier">{t('teamsDispatch.picker.earlier')}</PlainItem>
                    )}
                    {index < total - 1 && (
                      <PlainItem id="later">{t('teamsDispatch.picker.later')}</PlainItem>
                    )}
                    {total > 1 && <PlainSeparator />}
                    <PlainItem id="remove" isDestructive>
                      {t('teamsDispatch.picker.remove')}
                    </PlainItem>
                  </PlainMenu>
                </MenuTrigger>
              </li>
            );
          })}
        </ol>
      ) : (
        <span className={styles.empty}>{t('teamsDispatch.picker.empty')}</span>
      )}
      <span id={hintId} className="visually-hidden">
        {t('teamsDispatch.picker.keys')}
      </span>
      <MenuTrigger>
        <Button
          className={styles.add}
          isDisabled={isDisabled}
          aria-label={t('teamsDispatch.picker.addLabel', { what: label })}
        >
          <Plus aria-hidden="true" />
          {t('teamsDispatch.picker.add')}
        </Button>
        <PlainMenu
          aria-label={label}
          selectionMode="multiple"
          selectedKeys={value}
          className={styles.menu}
          onSelectionChange={(keys) => {
            if (keys === 'all') return;
            toggle([...keys] as WorkKind[]);
          }}
        >
          {WORK_KINDS.map((kind) => (
            <PlainItem key={kind} id={kind} textValue={kindName(kind, t)}>
              <span className={styles.option}>
                <span className={styles.optionName}>{kindName(kind, t)}</span>
                <span className={styles.optionHint}>{kindHint(kind, t)}</span>
              </span>
            </PlainItem>
          ))}
        </PlainMenu>
      </MenuTrigger>
    </div>
  );
}
