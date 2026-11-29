import { ChevronLeft, Eye, EyeOff, FolderPlus } from 'lucide-react';
import { Button as AriaButton, ToggleButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import buttonStyles from '@/ui/Button.module.css';
import { IconButton } from '@/ui/IconButton';
import { Tooltip } from '@/ui/Tooltip';
import styles from './PickerToolbar.module.css';
import type { Crumb } from './pickerNames';

export interface PickerToolbarProps {
  crumbs: Crumb[];
  canGoUp: boolean;
  upShortcut: string;
  showHidden: boolean;
  canMakeFolder: boolean;
  /** Folders are made only in a folder that has been listed. */
  isReady: boolean;
  onUp(): void;
  onCrumb(path: string): void;
  onShowHidden(show: boolean): void;
  onNewFolder(): void;
}

/** Above the list: one level up, the way here as names, and what can be done in the folder. */
export function PickerToolbar({
  crumbs,
  canGoUp,
  upShortcut,
  showHidden,
  canMakeFolder,
  isReady,
  onUp,
  onCrumb,
  onShowHidden,
  onNewFolder,
}: PickerToolbarProps) {
  const { t } = useTranslation();
  const last = crumbs.length - 1;
  return (
    <div className={styles.toolbar}>
      <IconButton
        label={t('desktopPicker.toolbar.up')}
        shortcut={upShortcut}
        icon={<ChevronLeft />}
        size="small"
        isDisabled={!canGoUp}
        onPress={onUp}
      />
      <nav className={styles.crumbs} aria-label={t('desktopPicker.crumbs.label')}>
        <ol className={styles.trail}>
          {crumbs.map((crumb, index) => (
            <li
              key={crumb.path}
              className={styles.crumb}
              data-last={index === last || undefined}
              style={{ flexShrink: index === last ? 0 : last - index }}
            >
              {index === last ? (
                <span className={styles.here} aria-current="location" title={crumb.label}>
                  {crumb.label}
                </span>
              ) : (
                <AriaButton
                  className={styles.link}
                  onPress={() => onCrumb(crumb.path)}
                  aria-label={crumb.label}
                >
                  <span className={styles.linkText}>{crumb.label}</span>
                </AriaButton>
              )}
              {index < last && (
                <span className={styles.separator} aria-hidden="true">
                  ›
                </span>
              )}
            </li>
          ))}
        </ol>
      </nav>
      <div className={styles.actions}>
        <Tooltip content={t('desktopPicker.toolbar.showHidden')}>
          <ToggleButton
            isSelected={showHidden}
            onChange={onShowHidden}
            aria-label={t('desktopPicker.toolbar.showHidden')}
            className={`${buttonStyles.button} ${styles.toggle}`}
            data-variant="plain"
            data-size="small"
            data-icon-only
          >
            {showHidden ? <Eye /> : <EyeOff />}
          </ToggleButton>
        </Tooltip>
        {canMakeFolder && (
          <Button
            variant="plain"
            size="small"
            icon={<FolderPlus />}
            className={styles.newFolder}
            data-new-folder
            isDisabled={!isReady}
            onPress={onNewFolder}
          >
            {t('desktopPicker.toolbar.newFolder')}
          </Button>
        )}
      </div>
    </div>
  );
}
