import { Store } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { apiError } from '@/ipc/errors';
import { classNames } from '@/ui/classNames';
import { EmptyState } from '@/ui/EmptyState';
import styles from './StoreClosedState.module.css';

interface StoreClosedStateProps {
  /** The settings page it stands on, whose use of the store it tells of. */
  place: 'developer' | 'plugins';
  className?: string;
}

/** 「應用商店還沒有對你開放」, where a member would look for it: nothing is wrong or to be done. */
export function StoreClosedState({ place, className }: StoreClosedStateProps) {
  const { t } = useTranslation();
  const { title } = describeError(
    apiError('store_closed', 'the store is closed'),
    currentLanguage(),
  );
  return (
    <EmptyState
      icon={<Store />}
      title={title}
      description={t(`store.closed.${place}`)}
      headingLevel={3}
      className={classNames(styles.closed, className)}
    />
  );
}
