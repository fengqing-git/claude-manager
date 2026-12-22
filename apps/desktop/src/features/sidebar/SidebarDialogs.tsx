import { Building2, Power } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isCopyBlocked, useCopyRestrictionText } from '@/features/accounts/copyRestriction';
import { useLabelChanges } from '@/features/terminal/conversationLabels';
import { RenameField } from '@/features/terminal/RenameField';
import type { InstanceView } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { RowTitle } from './rowTitles';
import { sidebarRow } from './sidebarDom';

/**
 * The account's Linux is not running: say so before continuing a conversation starts it. A copy
 * of a company seat kept stopped here can't start, so the dialog says why instead.
 */
export function StartAccountDialog({
  view,
  title,
  isOpen,
  onStart,
  onCancel,
}: {
  view: InstanceView;
  title: string;
  isOpen: boolean;
  onStart(): void;
  onCancel(): void;
}) {
  const { t } = useTranslation();
  const restriction = useCopyRestrictionText();
  const { name } = view.instance;
  if (isCopyBlocked(view.status)) {
    return (
      <AlertDialog
        isOpen={isOpen}
        onOpenChange={(open) => {
          if (!open) onCancel();
        }}
        icon={<Building2 />}
        title={t('sidebar.start.blockedTitle', { name })}
        actions={(close) => (
          <Button variant="primary" autoFocus onPress={close}>
            {t('common.close')}
          </Button>
        )}
      >
        <p>{restriction.passage}</p>
      </AlertDialog>
    );
  }
  return (
    <AlertDialog
      isOpen={isOpen}
      onOpenChange={(open) => {
        if (!open) onCancel();
      }}
      icon={<Power />}
      title={t('sidebar.start.title', { name })}
      actions={(close) => (
        <>
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button variant="primary" autoFocus onPress={onStart}>
            {t('sidebar.start.confirm')}
          </Button>
        </>
      )}
    >
      <p>{t('sidebar.start.body', { name, title })}</p>
    </AlertDialog>
  );
}

const ROW_TRIES = 20;
const ROW_RETRY_MS = 25;

/**
 * The field over the row being renamed; the row has the keyboard again once it is done, unless
 * the person went on to something else.
 */
export function RenameOver({
  list,
  rowKey,
  session,
  title,
  instance,
  onEnd,
}: {
  list: HTMLElement | null;
  rowKey: string;
  session: string;
  title: RowTitle;
  instance: InstanceView['instance']['id'];
  onEnd: () => void;
}) {
  const find = () => sidebarRow(list, rowKey);
  const [row, setRow] = useState(find);
  const { rename } = useLabelChanges(instance);
  const end = useRef(onEnd);
  end.current = onEnd;
  // biome-ignore lint/correctness/useExhaustiveDependencies: looked for once per row
  useEffect(() => {
    if (row) return;
    // A list that just came out over a narrow card lays its rows out a moment later.
    let tries = 0;
    const timer = setInterval(() => {
      const found = find();
      tries += 1;
      if (found) setRow(found);
      if (found || tries >= ROW_TRIES) clearInterval(timer);
      if (!found && tries >= ROW_TRIES) end.current();
    }, ROW_RETRY_MS);
    return () => clearInterval(timer);
  }, [row, rowKey]);
  if (!row) return null;
  const done = (hasLeft: boolean) => {
    onEnd();
    if (!hasLeft) setTimeout(() => find()?.focus(), 0);
  };
  return (
    <RenameField
      row={row}
      current={title.title}
      automatic={title.automatic}
      onCommit={(next, hasLeft) => {
        void rename(session, next);
        done(hasLeft);
      }}
      onCancel={done}
    />
  );
}
