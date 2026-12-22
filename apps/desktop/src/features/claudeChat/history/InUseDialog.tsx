import { Split } from 'lucide-react';
import { useRef } from 'react';
import { Dialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useInstances } from '@/ipc/queries';
import type { OpenConversation } from '@/ipc/types';
import { joinedCjk } from '@/lib/format';
import { isWindows } from '@/lib/platform';
import { useFormat } from '@/lib/useFormat';
import { ChatButton } from '../kit/ChatButton';
import dialogStyles from '../kit/ConfirmDialog.module.css';
import { ICON_SM } from '../kit/icons';
import styles from './InUseDialog.module.css';

/** Where a conversation is open, or, `isUnsure`, where it may be: nothing said so in time. */
export type OpenPlace = OpenConversation & { isUnsure?: true };

/** The places, by name, in the order the daemon gave them, each once. */
export function usePlaceNames(): (places: readonly OpenPlace[]) => string {
  const { t } = useTranslation();
  const format = useFormat();
  const { data: instances } = useInstances();
  return (places) => {
    const names = places.map((place) => {
      if (place.instance === undefined) {
        return t(
          isWindows() ? 'chat.history.inUse.windows.computer' : 'chat.history.inUse.computer',
        );
      }
      const view = instances?.find((candidate) => candidate.instance.id === place.instance);
      const name = view?.instance.name ?? t('chat.history.origin.otherAccount');
      return place.desktop ? t('chat.history.inUse.desktop', { name }) : name;
    });
    return format.list([...new Set(names)]);
  };
}

/**
 * The session is open somewhere else. Writing on in it from two places would interleave the
 * two, so forking is the first choice; taking it over anyway stays possible.
 */
export function InUseDialog({
  places,
  onFork,
  onTakeOver,
  onDismiss,
}: {
  places: readonly OpenPlace[] | null;
  onFork: () => void;
  onTakeOver: () => void;
  onDismiss: () => void;
}) {
  const { t } = useTranslation();
  const placeNames = usePlaceNames();
  // Kept while the dialog goes, so its words don't change on the way out.
  const last = useRef(places);
  if (places) last.current = places;
  const shown = last.current ?? [];
  const busy = shown.filter((place) => place.busy);
  const named = busy.length > 0 ? busy : shown;
  const isComputerOnly = named.every((place) => place.instance === undefined);
  const windows = isWindows() ? '.windows' : '';
  const known = isComputerOnly
    ? t(`chat.history.inUse${windows}.${busy.length > 0 ? 'busyComputer' : 'titleComputer'}`)
    : joinedCjk(
        t(`chat.history.inUse.${busy.length > 0 ? 'busyTitle' : 'title'}`, {
          place: placeNames(named),
        }),
      );
  const isUnsure = shown.some((place) => place.isUnsure);
  const title = isUnsure ? t('continueInDesktop.problem.unsure.title') : known;
  return (
    <ModalOverlay
      isOpen={places !== null}
      onOpenChange={(isOpen) => {
        if (!isOpen) onDismiss();
      }}
      isDismissable
      className={dialogStyles.overlay}
    >
      <Modal className={dialogStyles.frame}>
        <Dialog role="alertdialog" className={dialogStyles.dialog}>
          {({ close }) => (
            <>
              <Heading slot="title" className={dialogStyles.title}>
                {title}
              </Heading>
              <p className={dialogStyles.body}>{t('chat.history.inUse.body')}</p>
              <div className={styles.actions}>
                <ChatButton variant="ghost" onPress={close}>
                  {t('common.cancel')}
                </ChatButton>
                <ChatButton onPress={onTakeOver}>{t('chat.history.inUse.takeOver')}</ChatButton>
                <ChatButton variant="primary" onPress={onFork} autoFocus>
                  <Split {...ICON_SM} />
                  {t('chat.history.inUse.fork')}
                </ChatButton>
              </div>
            </>
          )}
        </Dialog>
      </Modal>
    </ModalOverlay>
  );
}
