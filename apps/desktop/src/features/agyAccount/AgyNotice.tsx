import { LogIn, TriangleAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import type { InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import styles from './AgyNotice.module.css';
import { agyProblem, agyStage } from './agyModel';
import { agyNoticeText } from './agyText';

/** On an account's card, once its Antigravity waits for the person: signing in, or something wrong. */
export function AgyNotice({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const text = agyNoticeText(t, view);
  if (text === null) return null;
  const { id: instanceId } = view.instance;
  const hasEnded = agyStage(view) === 'ended';
  const isKey = !hasEnded && agyProblem(view)?.kind === 'keyRefused';
  const Icon = hasEnded ? LogIn : TriangleAlert;
  return (
    <div className={styles.notice} role="status">
      <Icon aria-hidden="true" className={styles.icon} />
      <span className={styles.text}>{text}</span>
      <Button
        size="small"
        onPress={() =>
          dialogs.open(
            hasEnded || isKey
              ? { kind: 'agySignIn', instanceId, ...(isKey ? { way: 'key' as const } : {}) }
              : {
                  kind: 'accountSettings',
                  instanceId,
                  section: 'general',
                  field: 'antigravity',
                },
          )
        }
      >
        {t(
          hasEnded
            ? 'agy.account.signIn.button'
            : isKey
              ? 'agy.account.key.replace'
              : 'agy.account.notice.show',
        )}
      </Button>
    </div>
  );
}
