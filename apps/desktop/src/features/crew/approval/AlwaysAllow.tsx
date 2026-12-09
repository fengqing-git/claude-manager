import { useTranslation } from 'react-i18next';
import { Checkbox } from '@/ui/Checkbox';
import { classNames } from '@/ui/classNames';
import styles from './Approval.module.css';

/**
 * A yes that stands for the rest of the task, to this very command only. It goes with an
 * approval and never with a no.
 */
export function AlwaysAllow({
  isSelected,
  isDisabled,
  isCompact = false,
  onChange,
}: {
  isSelected: boolean;
  isDisabled: boolean;
  isCompact?: boolean;
  onChange: (isSelected: boolean) => void;
}) {
  const { t } = useTranslation();
  return (
    <Checkbox
      className={classNames(styles.always, isCompact && styles.compact)}
      isSelected={isSelected}
      isDisabled={isDisabled}
      onChange={onChange}
      description={isCompact ? undefined : t('crewTask.approval.alwaysHint')}
    >
      {t('crewTask.approval.always')}
    </Checkbox>
  );
}
