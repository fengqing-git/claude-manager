import { Trash } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import type { SharePage } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import styles from './DeleteSharePageDialog.module.css';
import { displayLink } from './pageText';
import { useDeleteSharePage } from './useSharePageActions';

/** Stands in for the link while the sentence is translated, so the link can be drawn apart. */
const LINK_MARK = '\uE000';

/** Names the page and says plainly that its link stops working at once, for good. */
export function DeleteSharePageDialog({ page, ...props }: ModalProps & { page: SharePage }) {
  const { t } = useTranslation();
  const [before = '', after = ''] = t('sharePages.delete.body', { link: LINK_MARK }).split(
    LINK_MARK,
  );
  const remove = useDeleteSharePage({
    onDeleted: (deleted) => {
      props.onOpenChange(false);
      showToast({ tone: 'success', title: t('sharePages.delete.done', { title: deleted.title }) });
    },
  });
  return (
    <AlertDialog
      {...props}
      tone="danger"
      icon={<Trash />}
      title={t('sharePages.delete.title', { title: page.title })}
      actions={(close) => (
        <>
          <Button onPress={close} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            isPending={remove.isPending}
            onPress={() => remove.mutate(page)}
          >
            {t('sharePages.delete.confirm')}
          </Button>
        </>
      )}
    >
      <p>
        {before}
        <span className={styles.link}>{displayLink(page.url)}</span>
        {after}
      </p>
      {remove.error && <ErrorNotice error={toApiError(remove.error)} />}
    </AlertDialog>
  );
}
