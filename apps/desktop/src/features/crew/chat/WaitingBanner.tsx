import { ChevronRight } from 'lucide-react';
import { useRef } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { Collapse } from '@/lib/motion/Collapse';
import { useTray } from '../rail/inbox/useTray';
import styles from './WaitingBanner.module.css';

/**
 * Where the list and its 「等你決定」 are out of sight, over a task shown at the side or over the
 * lineup (`isAcross`): how much else waits for the person, and the way back to it.
 */
export function WaitingBanner({
  count,
  isAcross = false,
  onShow,
}: {
  count: number;
  isAcross?: boolean;
  onShow: () => void;
}) {
  const { t } = useTranslation();
  // It says what it held while it folds away.
  const shown = useRef(count);
  if (count > 0) shown.current = count;
  return (
    <Collapse isOpen={count > 0} className={styles.frame}>
      <Button className={styles.banner} data-across={isAcross || undefined} onPress={onShow}>
        <span className={styles.dot} aria-hidden="true" />
        <span className={styles.words}>
          {t('crewRail.elsewhere.waiting', { count: shown.current })}
        </span>
        <span className={styles.show}>{t('crewRail.elsewhere.show')}</span>
        <ChevronRight className={styles.chevron} aria-hidden="true" />
      </Button>
    </Collapse>
  );
}

/** Across the page while the lineup is shown in the conversation's place. */
export function WaitingOnLineup({
  project,
  isShown,
  onShow,
}: {
  project: string;
  isShown: boolean;
  onShow: () => void;
}) {
  const { entries } = useTray(project);
  return <WaitingBanner count={isShown ? entries.length : 0} isAcross onShow={onShow} />;
}
