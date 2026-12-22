import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import type { InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import styles from './MovingNotice.module.css';
import { usePlaceText } from './usePlaceText';

export interface MovingNoticeProps {
  view: InstanceView;
  /** 「複製沙箱 · 42%」. */
  progress: string;
  className?: string;
}

/** While an account's sandbox moves: where it goes, how far it is, and the way to more of it. */
export function MovingNotice({ view, ...props }: MovingNoticeProps) {
  const { state } = view.status;
  return state.kind === 'moving' ? (
    <Notice {...props} instanceId={view.instance.id} to={state.to} />
  ) : null;
}

function Notice({
  instanceId,
  to,
  progress,
  className,
}: Omit<MovingNoticeProps, 'view'> & { instanceId: string; to: string }) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const places = usePlaceText();
  return (
    <div className={className}>
      <span className={styles.to}>{places.moving(to)}</span>
      <span className={styles.progress}>{progress}</span>
      <Button size="small" onPress={() => dialogs.open({ kind: 'moveDisk', instanceId })}>
        {t('disks.move.showProgress')}
      </Button>
    </div>
  );
}
