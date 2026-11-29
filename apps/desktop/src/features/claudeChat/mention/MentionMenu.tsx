import { File, Folder } from 'lucide-react';
import { useEffect, useLayoutEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { announce } from '@/ui/LiveRegion';
import { ICON_SM } from '../kit/icons';
import type { FileEntry } from './fileList';
import styles from './MentionMenu.module.css';
import type { MentionState } from './useMentionMenu';

const LRM = '‎';

/** `src/auth/token.rs` → `token.rs` in `src/auth`; a folder keeps its `/`. */
function splitPath(entry: FileEntry): { name: string; folder: string } {
  const bare = entry.path.endsWith('/') ? entry.path.slice(0, -1) : entry.path;
  const cut = bare.lastIndexOf('/');
  return { name: entry.path.slice(cut + 1), folder: cut < 0 ? '' : bare.slice(0, cut) };
}

/**
 * The `@` file list, above the message box where the slash commands show. A box that names more
 * than files (協作's roles and members) lists those first, each list under its heading; one with
 * no match is left out.
 */
export function MentionMenu({ mention }: { mention: MentionState }) {
  const { t } = useTranslation();
  const { isOpen, rows, line, extra } = mention;
  const emptyText = mention.emptyText ?? t('chat.mention.empty');

  // Rows are read as the highlight moves; an answer with none is said once, as it shows.
  useLayoutEffect(() => {
    if (line === 'empty') announce(emptyText);
    else if (line === 'failed') announce(t('chat.mention.failed'));
  }, [line, emptyText, t]);

  // A list that names more than files can outgrow its room: the highlight stays in view.
  const isGrouped = extra !== null;
  const activeId = isOpen ? mention.optionId(mention.active) : null;
  useEffect(() => {
    if (!isGrouped || activeId === null) return;
    document.getElementById(activeId)?.scrollIntoView?.({ block: 'nearest' });
  }, [isGrouped, activeId]);

  if (!isOpen) return null;
  const extraRows = extra?.rows ?? [];
  const option = (index: number, content: React.ReactNode, key: string) => (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the message box keeps the keyboard and points here with aria-activedescendant.
    // biome-ignore lint/a11y/useFocusableInteractive: the message box keeps the focus, as a combobox does.
    <div
      key={key}
      id={mention.optionId(index)}
      role="option"
      aria-selected={index === mention.active}
      className={styles.row}
      data-active={index === mention.active || undefined}
      onMouseDown={(event) => event.preventDefault()}
      onMouseEnter={() => mention.setActive(index)}
      onClick={() => mention.pick(index)}
    >
      {content}
    </div>
  );
  const files = rows.map((entry, at) => {
    const { name, folder } = splitPath(entry);
    const Icon = entry.isDir ? Folder : File;
    return option(
      extraRows.length + at,
      <>
        <Icon {...ICON_SM} className={styles.icon} />
        <span className={styles.name}>{name}</span>{' '}
        {/* Marks around the path keep its slashes in place in a right-to-left box. */}
        {folder && <span className={styles.folder}>{`${LRM}${folder}${LRM}`}</span>}
        {entry.isDir && <span className="visually-hidden"> {t('chat.mention.folder')}</span>}
      </>,
      `file:${entry.path}`,
    );
  });
  return (
    <div className={styles.menu}>
      <div
        id={mention.listId}
        role="listbox"
        aria-label={t('chat.mention.label')}
        className={styles.list}
        data-grouped={isGrouped || undefined}
      >
        {extra === null ? (
          files
        ) : (
          <>
            {extraRows.length > 0 && (
              // biome-ignore lint/a11y/useSemanticElements: a group of a listbox's options; a fieldset holds form fields.
              <div role="group" aria-label={extra.label} className={styles.group}>
                <div className={styles.heading} aria-hidden="true">
                  {extra.label}
                </div>
                {extraRows.map((item, index) =>
                  option(
                    index,
                    <>
                      <span className={styles.face} aria-hidden="true">
                        {item.icon}
                      </span>
                      <span className={styles.name}>{item.name}</span>{' '}
                      {item.detail && <span className={styles.detail}>{item.detail}</span>}
                    </>,
                    `item:${item.key}`,
                  ),
                )}
              </div>
            )}
            {rows.length > 0 && mention.filesLabel && (
              // biome-ignore lint/a11y/useSemanticElements: a group of a listbox's options; a fieldset holds form fields.
              <div role="group" aria-label={mention.filesLabel} className={styles.group}>
                <div className={styles.heading} aria-hidden="true">
                  {mention.filesLabel}
                </div>
                {files}
              </div>
            )}
          </>
        )}
      </div>
      {line && (
        <div className={styles.line} data-line={line}>
          {line === 'empty' ? emptyText : t(`chat.mention.${line}`)}
        </div>
      )}
      {mention.isPartial && <div className={styles.line}>{t('chat.mention.partial')}</div>}
    </div>
  );
}
