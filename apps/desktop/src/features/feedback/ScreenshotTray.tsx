import { CircleAlert, ImagePlus, X } from 'lucide-react';
import { useId, useRef } from 'react';
import { Button as AriaButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { isWindows } from '@/lib/platform';
import { IconButton } from '@/ui/IconButton';
import { Spinner } from '@/ui/Spinner';
import styles from './ScreenshotTray.module.css';
import type { Screenshot } from './useFeedbackDraft';

export interface ScreenshotTrayProps {
  screenshots: readonly Screenshot[];
  limit: number;
  /** Something is being dragged over the window. */
  isDropTarget: boolean;
  isDisabled?: boolean;
  onPick: (files: readonly File[]) => void;
  onRemove: (key: string) => void;
}

/** Screenshots attached to a report: dropped, pasted or picked, shown as small tiles. */
export function ScreenshotTray({
  screenshots,
  limit,
  isDropTarget,
  isDisabled,
  onPick,
  onRemove,
}: ScreenshotTrayProps) {
  const { t } = useTranslation();
  const input = useRef<HTMLInputElement>(null);
  const labelId = useId();
  const hintId = useId();
  const isFull = screenshots.length >= limit;
  return (
    <div className={styles.field}>
      <span id={labelId} className={styles.label}>
        {t('feedback.screenshots.label')}
      </span>
      <ul
        className={styles.tray}
        data-drop-target={(isDropTarget && !isFull) || undefined}
        aria-labelledby={labelId}
        aria-describedby={hintId}
      >
        {screenshots.map((shot) => (
          <li key={shot.key} className={styles.tile} data-status={shot.status}>
            {shot.status === 'added' && (
              <img className={styles.image} src={shot.image.thumbnail} alt={shot.name} />
            )}
            {shot.status === 'adding' && (
              <span className={styles.state} role="status">
                <Spinner size="small" />
                <span className="visually-hidden">
                  {t('feedback.screenshots.adding', { name: shot.name })}
                </span>
              </span>
            )}
            {shot.status === 'failed' && (
              <span
                className={styles.state}
                role="img"
                title={t('feedback.screenshots.failed', { name: shot.name })}
                aria-label={t('feedback.screenshots.failed', { name: shot.name })}
              >
                <CircleAlert />
              </span>
            )}
            <IconButton
              className={styles.remove}
              size="small"
              icon={<X />}
              label={t('feedback.screenshots.remove', { name: shot.name })}
              onPress={() => onRemove(shot.key)}
            />
          </li>
        ))}
        {!isFull && (
          <li className={styles.addTile} data-alone={screenshots.length === 0 || undefined}>
            <AriaButton
              className={styles.add}
              isDisabled={isDisabled}
              onPress={() => input.current?.click()}
            >
              <ImagePlus aria-hidden="true" />
              <span>
                {isDropTarget ? t('feedback.screenshots.drop') : t('feedback.screenshots.choose')}
              </span>
            </AriaButton>
          </li>
        )}
      </ul>
      <p id={hintId} className={styles.hint} data-inside={screenshots.length === 0 || undefined}>
        {isFull
          ? t('feedback.screenshots.full', { limit })
          : t('feedback.screenshots.hint', { shortcut: isWindows() ? 'Ctrl+V' : '⌘V', limit })}
      </p>
      <input
        ref={input}
        type="file"
        accept="image/*"
        multiple
        hidden
        tabIndex={-1}
        onChange={(event) => {
          const files = [...(event.currentTarget.files ?? [])];
          event.currentTarget.value = '';
          if (files.length > 0) onPick(files);
        }}
      />
    </div>
  );
}
