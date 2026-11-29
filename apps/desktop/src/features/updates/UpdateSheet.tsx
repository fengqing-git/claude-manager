import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { UpdateAction } from './UpdateAction';
import { UpdateDetails, useReleaseMeta } from './UpdateDetails';
import { useAppUpdate } from './useAppUpdate';

/** A newer version: what changed and how big it is, then download it and install it. */
export function UpdateSheet(props: ModalProps) {
  const { t } = useTranslation();
  const update = useAppUpdate();
  const meta = useReleaseMeta(update);
  const { latest, status } = update;
  const { onOpenChange } = props;

  // Installed, or nothing newer after all: there is nothing left to show.
  const isGone = status !== undefined && !latest;
  useEffect(() => {
    if (isGone) onOpenChange(false);
  }, [isGone, onOpenChange]);

  return (
    <Sheet
      {...props}
      size="medium"
      title={latest ? t('appUpdate.title', { version: latest.version }) : t('appUpdate.row')}
      description={[meta, status && t('appUpdate.current', { version: status.current })]
        .filter(Boolean)
        .join(' · ')}
      isDismissable={!update.isInstalling}
      footer={(close) => (
        <>
          <Button onPress={close} isDisabled={update.isInstalling}>
            {t('appUpdate.later')}
          </Button>
          {/* Waiting shows in the banner from then on. */}
          <UpdateAction update={update} onWaitStarted={close} />
        </>
      )}
    >
      <UpdateDetails update={update} />
    </Sheet>
  );
}
