import { Languages } from 'lucide-react';
import { ToggleButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { Tooltip } from '@/ui/Tooltip';
import styles from './OriginalToggle.module.css';

/** Words Claude Manager wrote in English, read in the person's language: pressed, as written. */
export function OriginalToggle({
  isOriginal,
  onChange,
}: {
  isOriginal: boolean;
  onChange: (isOriginal: boolean) => void;
}) {
  const { t } = useTranslation();
  return (
    <Tooltip content={t('crew.original.hint')} placement="top">
      <ToggleButton className={styles.toggle} isSelected={isOriginal} onChange={onChange}>
        <Languages size={12} strokeWidth={2} aria-hidden="true" />
        {t('crew.original.label')}
      </ToggleButton>
    </Tooltip>
  );
}
