import { Lock, PencilLine } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { Select, SelectItem } from '@/ui/Select';
import styles from './FolderModeSelect.module.css';

type Mode = 'write' | 'read';

export interface FolderModeSelectProps {
  /** Names whose access this is, since the row around it may not. */
  'aria-label': string;
  isReadOnly: boolean;
  onChange: (isReadOnly: boolean) => void;
}

/** Whether one account may change a shared folder or only read it. */
export function FolderModeSelect({ isReadOnly, onChange, ...props }: FolderModeSelectProps) {
  const { t } = useTranslation();
  const value: Mode = isReadOnly ? 'read' : 'write';
  return (
    <Select<Mode>
      aria-label={props['aria-label']}
      width="auto"
      className={styles.select}
      value={value}
      onChange={(mode) => {
        if (mode !== value) onChange(mode === 'read');
      }}
    >
      <SelectItem id="write" icon={<PencilLine className={styles.icon} />}>
        {t('folders.mode.write')}
      </SelectItem>
      <SelectItem id="read" icon={<Lock className={styles.icon} />}>
        {t('folders.mode.read')}
      </SelectItem>
    </Select>
  );
}
