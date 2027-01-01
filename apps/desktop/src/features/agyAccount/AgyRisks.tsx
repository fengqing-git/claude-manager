import {
  AppWindow,
  CircleAlert,
  CircleUser,
  MapPin,
  Scale,
  ScreenShare,
  Users,
} from 'lucide-react';
import { useEffect, useId, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import styles from './AgyRisks.module.css';
import { useUnfoldedInSight } from './useUnfoldedInSight';

const RISKS = [
  // What can bring it about.
  { id: 'suspended', Icon: CircleAlert },
  { id: 'thirdParty', Icon: AppWindow },
  { id: 'shared', Icon: ScreenShare },
  // What it is like then: `family` goes on from who said so in `appeal`.
  { id: 'appeal', Icon: Scale },
  { id: 'family', Icon: Users },
  { id: 'others', Icon: CircleUser },
  { id: 'region', Icon: MapPin },
] as const;

/**
 * What Google has done to people who signed in, read before anybody does so here: only its own
 * button goes on. The way without that risk stands beside it, and stands out.
 */
export function AgyRisks({
  hasKey,
  onUseKey,
  onGoOn,
  onCancel,
}: {
  /** The account works with a key already, which it may as well go on with. */
  hasKey: boolean;
  onUseKey: () => void;
  onGoOn: () => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const titleId = useId();
  const panel = useRef<HTMLElement>(null);
  // Read out from its title on, with the buttons next.
  useEffect(() => panel.current?.focus({ preventScroll: true }), []);
  useUnfoldedInSight(panel);
  return (
    <section ref={panel} tabIndex={-1} className={styles.risks} aria-labelledby={titleId}>
      <h4 id={titleId} className={styles.title}>
        {t('agy.account.risks.title')}
      </h4>
      <ul className={styles.list}>
        {RISKS.map(({ id, Icon }) => (
          <li key={id} data-risk={id}>
            <Icon aria-hidden="true" />
            <span>{t(`agy.account.risks.${id}`)}</span>
          </li>
        ))}
      </ul>
      <p className={styles.advice}>{t('agy.account.risks.advice')}</p>
      <div className={styles.actions}>
        {!hasKey && (
          <Button size="small" variant="plain" onPress={onCancel}>
            {t('common.cancel')}
          </Button>
        )}
        <Button size="small" onPress={onGoOn}>
          {t('agy.account.risks.goOn')}
        </Button>
        <Button size="small" variant="primary" onPress={hasKey ? onCancel : onUseKey}>
          {t(`agy.account.risks.${hasKey ? 'keepKey' : 'useKey'}`)}
        </Button>
      </div>
    </section>
  );
}
