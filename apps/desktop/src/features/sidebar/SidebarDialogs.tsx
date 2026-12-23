import { Building2, HardDrive, Unplug } from 'lucide-react';
import { type ReactNode, useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { missingDisk } from '@/features/accounts/accountStatus';
import { isCopyBlocked, useCopyRestrictionText } from '@/features/accounts/copyRestriction';
import { useLabelChanges } from '@/features/terminal/conversationLabels';
import { RenameField } from '@/features/terminal/RenameField';
import { currentLanguage } from '@/i18n';
import { describeDiskMissing } from '@/i18n/diskText';
import { describeError, type ErrorText } from '@/i18n/errorText';
import type { InstanceView } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { RowTitle } from './rowTitles';
import { sidebarRow } from './sidebarDom';
import { useLast } from './useLast';

/** Why the account can't start now, in full; null once it can. */
function useCantStartReason(view: InstanceView): { icon: ReactNode; text: string } | null {
  const { t } = useTranslation();
  const restriction = useCopyRestrictionText();
  const { instance, status } = view;
  if (isCopyBlocked(status)) return { icon: <Building2 />, text: restriction.passage };
  const language = currentLanguage();
  const passage = ({ title, hint }: ErrorText) => title + (language === 'en' ? '. ' : '。') + hint;
  const missing = missingDisk(status);
  if (missing) {
    const text = passage(describeDiskMissing(missing.cause, missing.path, t));
    return { icon: <Unplug />, text };
  }
  if (status.state.kind !== 'moving') return null;
  const moving = {
    code: 'disk_move_in_progress',
    message: 'disk_move_in_progress',
    params: { account: instance.name },
  } as const;
  return { icon: <HardDrive />, text: passage(describeError(moving, language)) };
}

/**
 * Why no conversation can be taken up in an account that can't start: the company keeps this copy
 * of its seat stopped here, its sandbox is being moved, or the disk it is on is missing.
 */
export function CantStartDialog({
  view,
  isOpen,
  onClose,
}: {
  view: InstanceView;
  isOpen: boolean;
  onClose(): void;
}) {
  const { t } = useTranslation();
  const whyId = useId();
  const reason = useLast(useCantStartReason(view));
  if (!reason) return null;
  return (
    <AlertDialog
      isOpen={isOpen}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      icon={reason.icon}
      describedBy={whyId}
      title={t('sidebar.cantStart.title', { name: view.instance.name })}
      actions={(close) => (
        <Button variant="primary" autoFocus onPress={close}>
          {t('common.close')}
        </Button>
      )}
    >
      <p id={whyId}>{reason.text}</p>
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
