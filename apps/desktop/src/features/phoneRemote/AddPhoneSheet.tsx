import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { useCountdown } from '@/features/auth/useCountdown';
import type { PairingView, PhoneNotice } from '@/ipc/types';
import { useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { announce } from '@/ui/LiveRegion';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import styles from './AddPhoneSheet.module.css';
import { OutcomePanel, QrPanel, RequestPanel } from './PairingPanels';
import { PhoneNotices } from './PhoneNotices';
import { formatCountdown } from './phoneText';
import { type PairingStage, usePairing } from './usePairing';

/** What a screen reader hears when the sheet changes by itself. */
function useAnnouncements(stage: PairingStage) {
  const { t } = useTranslation();
  const name = stage.kind === 'requested' ? stage.request.name : null;
  const pairedName = stage.kind === 'paired' ? stage.name : null;
  const limit = stage.kind === 'limit' ? stage.limit : null;
  useEffect(() => {
    if (stage.kind === 'requested' && name) {
      announce(t('settings.phone.pairing.requested', { name }));
    } else if (stage.kind === 'paired' && pairedName) {
      announce(t('settings.phone.pairing.paired', { name: pairedName }));
    } else if (stage.kind === 'qrExpired') {
      announce(t('settings.phone.pairing.expired'));
    } else if (stage.kind === 'timedOut') {
      announce(t('settings.phone.pairing.timedOut'));
    } else if (stage.kind === 'conflict') {
      announce(t('settings.phone.pairing.conflict'));
    } else if (stage.kind === 'withdrawn') {
      announce(t('settings.phone.pairing.withdrawn'));
    } else if (stage.kind === 'limit' && limit !== null) {
      announce(t('settings.phone.limit', { count: limit }));
    }
  }, [stage.kind, name, pairedName, limit, t]);
}

export interface AddPhoneSheetProps extends ModalProps {
  initial?: PairingView;
  notices?: readonly PhoneNotice[];
}

/**
 * 「加入手機」: the system verifies the person, then a QR code that runs out, then the phone
 * that asked with the code both screens show — 拒絕 has the focus — and how it ended. Closing
 * at any point ends the pairing, and the QR text never outlives the sheet. The window stays visible
 * to screen sharing and remote desktops, which some people see this computer through: what keeps
 * a stranger out is the code both screens show and 允許 here. A phone that signed in to the member and isn't paired
 * here is pointed out on top.
 */
export function AddPhoneSheet({ initial, notices = [], ...props }: AddPhoneSheetProps) {
  const { t } = useTranslation();
  const now = useNow(30_000);
  const { stage, allow, regenerate, expire } = usePairing(initial);
  const newPhones = notices.filter((notice) => notice.kind === 'newPhone');
  const deadline =
    stage.kind === 'waiting'
      ? stage.expiresAt
      : stage.kind === 'requested'
        ? Date.parse(stage.request.expiresAt)
        : null;
  const secondsLeft = useCountdown(deadline);
  useAnnouncements(stage);

  useEffect(() => {
    if (deadline !== null && secondsLeft === 0) expire();
  }, [deadline, secondsLeft, expire]);

  const isQrStage =
    stage.kind === 'starting' ||
    stage.kind === 'verifyFailed' ||
    stage.kind === 'waiting' ||
    stage.kind === 'qrExpired';

  return (
    <Sheet
      {...props}
      size="small"
      title={t('settings.phone.pairing.title')}
      // A stray click outside must not refuse a phone that is asking.
      isDismissable={stage.kind !== 'requested'}
      footer={(close) => (
        <Footer
          key={stage.kind}
          stage={stage}
          secondsLeft={secondsLeft}
          close={close}
          allow={() => void allow()}
          regenerate={regenerate}
        />
      )}
    >
      <PhoneNotices notices={newPhones} now={now} layout="stacked" className={styles.notices} />
      <div key={isQrStage ? 'qr' : stage.kind} className={styles.stage}>
        {isQrStage ? (
          <QrPanel stage={stage} secondsLeft={secondsLeft} />
        ) : stage.kind === 'requested' ? (
          <RequestPanel request={stage.request} presence={stage.problem ?? null} />
        ) : (
          <OutcomePanel stage={stage} />
        )}
      </div>
    </Sheet>
  );
}

interface FooterProps {
  stage: PairingStage;
  secondsLeft: number;
  close: () => void;
  allow: () => void;
  regenerate: () => void;
}

function Footer({ stage, secondsLeft, close, allow, regenerate }: FooterProps) {
  const { t } = useTranslation();
  switch (stage.kind) {
    case 'starting':
    case 'waiting':
      // Keeps the keyboard in the footer while the code is made again.
      return (
        <Button onPress={close} autoFocus>
          {t('common.cancel')}
        </Button>
      );
    case 'requested':
      return (
        <>
          <span className={styles.footerNote}>
            {t('settings.phone.pairing.requestExpiresIn', {
              time: formatCountdown(secondsLeft),
            })}
          </span>
          {/* Closing refuses the phone, so 拒絕 is the safe default. */}
          <Button onPress={close} isDisabled={stage.isAllowing} autoFocus>
            {t('settings.phone.pairing.decline')}
          </Button>
          <Button variant="primary" isPending={stage.isAllowing} onPress={allow}>
            {t('settings.phone.pairing.allow')}
          </Button>
        </>
      );
    case 'verifyFailed':
      return (
        <>
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button variant="primary" onPress={regenerate} autoFocus>
            {t('common.retry')}
          </Button>
        </>
      );
    case 'paired':
    case 'limit':
      return (
        <Button variant="primary" onPress={close} autoFocus>
          {t('common.done')}
        </Button>
      );
    default:
      return (
        <>
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button variant="primary" onPress={regenerate} autoFocus>
            {stage.kind === 'beginFailed'
              ? t('common.retry')
              : t('settings.phone.pairing.regenerate')}
          </Button>
        </>
      );
  }
}
