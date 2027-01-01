import { ArrowUpRight, Split } from 'lucide-react';
import { useId, useRef } from 'react';
import { Dialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { goToChat } from '@/features/deskNotices/goToChat';
import { useInstances } from '@/ipc/queries';
import type { ChatRef, OpenConversation } from '@/ipc/types';
import { joinedCjk } from '@/lib/format';
import { isWindows } from '@/lib/platform';
import { useFormat } from '@/lib/useFormat';
import { ChatButton } from '../kit/ChatButton';
import dialogStyles from '../kit/ConfirmDialog.module.css';
import { ICON_SM } from '../kit/icons';
import { providerName, type SaidProvider } from '../provider';
import styles from './InUseDialog.module.css';

/**
 * Where a conversation is open, or, `isUnsure`, where it may be, if anywhere: nothing said so in
 * time. `chat`: the conversation there, in another account, which this window can go to.
 */
export type OpenPlace = OpenConversation & { isUnsure?: true; chat?: ChatRef };

/** Stands in a button's words for the name, which is drawn apart. */
const NAME = '\u{e000}';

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

/** 「前往 Work」: a long name is cut, the words around it stay. */
function GoLabel({ name }: { name: string }) {
  const { t } = useTranslation();
  const [before = '', after = ''] = t('chat.history.inUse.go', { name: NAME }).split(NAME);
  return (
    <span className={styles.go}>
      {joinedCjk(before + name.charAt(0)).slice(0, -1)}
      <bdi className={styles.name}>{name}</bdi>
      {joinedCjk(name.slice(-1) + after).slice(1)}
    </span>
  );
}

/** The first of the places this window can go to, with its account's name. */
function useWayThere(places: readonly OpenPlace[]): { chat: ChatRef; name: string } | null {
  const { data: instances } = useInstances();
  for (const { chat } of places) {
    const view = instances?.find((candidate) => candidate.instance.id === chat?.instance);
    if (chat && view) return { chat, name: view.instance.name };
  }
  return null;
}

/**
 * The session is open somewhere else. Going there is the first choice, or a fork where no account
 * has it to go to. Taking it up here stops nothing there and mixes what the two write, so that
 * stays out of the way, with its consequence beside it. When nothing could say whether it is open,
 * the words don't claim that it is.
 */
export function InUseDialog({
  places,
  provider,
  onFork,
  onTakeOver,
  onDismiss,
}: {
  places: readonly OpenPlace[] | null;
  /** Whom the conversation is with. */
  provider: SaidProvider;
  onFork: () => void;
  onTakeOver: () => void;
  onDismiss: () => void;
}) {
  const { t } = useTranslation();
  const placeNames = usePlaceNames();
  const bodyId = useId();
  const noteId = useId();
  // Kept while the dialog goes, so its words don't change on the way out.
  const last = useRef({ places, provider });
  if (places) last.current = { places, provider };
  const shown = last.current.places ?? [];
  const busy = shown.filter((place) => place.busy);
  const named = busy.length > 0 ? busy : shown;
  const there = useWayThere(named);
  const isComputerOnly = named.every((place) => place.instance === undefined);
  const windows = isWindows() ? '.windows' : '';
  const known = isComputerOnly
    ? t(`chat.history.inUse${windows}.${busy.length > 0 ? 'busyComputer' : 'titleComputer'}`)
    : joinedCjk(
        t(`chat.history.inUse.${busy.length > 0 ? 'busyTitle' : 'title'}`, {
          place: placeNames(named),
          name: providerName(last.current.provider),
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
      <Modal className={styles.frame}>
        <Dialog role="alertdialog" aria-describedby={bodyId} className={dialogStyles.dialog}>
          {({ close }) => (
            <>
              <Heading slot="title" className={dialogStyles.title}>
                {title}
              </Heading>
              <p id={bodyId} className={dialogStyles.body}>
                {t(`chat.history.inUse.${isUnsure ? 'unsureBody' : 'body'}`)}
              </p>
              <div className={styles.actions}>
                <ChatButton variant="ghost" onPress={close}>
                  {t('common.cancel')}
                </ChatButton>
                <ChatButton
                  variant={there ? 'secondary' : 'primary'}
                  onPress={onFork}
                  autoFocus={!there}
                >
                  <Split {...ICON_SM} />
                  {t('chat.history.inUse.fork')}
                </ChatButton>
                {there && (
                  <ChatButton
                    variant="primary"
                    onPress={() => {
                      onDismiss();
                      goToChat(there.chat);
                    }}
                    autoFocus
                  >
                    <ArrowUpRight {...ICON_SM} />
                    <GoLabel name={there.name} />
                  </ChatButton>
                )}
              </div>
              <div className={styles.aside}>
                <p id={noteId} className={styles.note}>
                  {t(`chat.history.inUse.${isUnsure ? 'unsureNote' : 'takeOverNote'}`)}
                </p>
                <ChatButton
                  variant="ghost"
                  size="small"
                  aria-describedby={noteId}
                  onPress={onTakeOver}
                >
                  {t('chat.history.inUse.takeOver')}
                </ChatButton>
              </div>
            </>
          )}
        </Dialog>
      </Modal>
    </ModalOverlay>
  );
}
