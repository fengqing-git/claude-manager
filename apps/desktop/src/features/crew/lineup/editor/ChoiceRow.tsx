import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Select, SelectItem } from '@/ui/Select';
import styles from './MainPanel.module.css';

// No model and no effort is called so.
const DEFAULT = ':default';

/** One of a card's choices, 「預設」 first. */
export function ChoiceRow({
  label,
  value,
  onChange,
  onOpenChange,
  children,
}: {
  label: string;
  value: string | undefined;
  onChange: (value: string | undefined) => void;
  onOpenChange?: (isOpen: boolean) => void;
  /** What there is besides 「預設」. */
  children: ReactNode;
}) {
  const { t } = useTranslation();
  return (
    <div className={styles.row}>
      <span className={styles.rowLabel} aria-hidden="true">
        {label}
      </span>
      <Select<string>
        aria-label={label}
        value={value ?? DEFAULT}
        onChange={(next) => onChange(next === DEFAULT ? undefined : next)}
        onOpenChange={onOpenChange}
        className={styles.select}
      >
        <SelectItem id={DEFAULT}>{t('crewLineup.editor.default')}</SelectItem>
        {children}
      </Select>
    </div>
  );
}
