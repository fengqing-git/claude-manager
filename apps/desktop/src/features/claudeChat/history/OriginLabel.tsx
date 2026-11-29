import { Monitor, UserRound } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { isWindows } from '@/lib/platform';
import { classNames } from '@/ui/classNames';
import styles from './OriginLabel.module.css';
import type { Origin } from './useOrigins';

/** The short name of the place a conversation started. */
export function useOriginName(): (origin: Origin) => string {
  const { t } = useTranslation();
  return (origin) => {
    if (origin.kind === 'account') return origin.view.instance.name;
    if (origin.kind === 'otherAccount') return t('chat.history.origin.otherAccount');
    return t(isWindows() ? 'chat.history.origin.windows.computer' : 'chat.history.origin.computer');
  };
}

function Face({ origin }: { origin: Origin }) {
  if (origin.kind === 'account') {
    return <AccountAvatar instance={origin.view.instance} size="tiny" />;
  }
  return (
    <span className={styles.glyph} aria-hidden="true">
      {origin.kind === 'computer' ? <Monitor /> : <UserRound />}
    </span>
  );
}

/** A quiet note of where a conversation started, for one that another place began. */
export function OriginLabel({ origin, className }: { origin: Origin; className?: string }) {
  const { t } = useTranslation();
  const place = useOriginName()(origin);
  return (
    <span className={classNames(styles.origin, className)}>
      <Face origin={origin} />
      <span className={styles.name} aria-hidden="true">
        {place}
      </span>
      <span className="visually-hidden">{t('chat.history.origin.from', { place })}</span>
    </span>
  );
}
