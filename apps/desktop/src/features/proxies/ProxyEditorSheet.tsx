import { TriangleAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { isActive } from '@/features/accounts/accountStatus';
import { useInstances, useProxy } from '@/ipc/queries';
import type { ProxyId } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import styles from './ProxyEditorSheet.module.css';
import { ProxyFormFields } from './ProxyFormFields';
import { useProxyDraft } from './useProxyDraft';

export interface ProxyEditorSheetProps extends ModalProps {
  proxyId?: ProxyId;
}

/** Adds a proxy, or edits one; the proxy is only saved when the person says so. */
export function ProxyEditorSheet({ proxyId, ...props }: ProxyEditorSheetProps) {
  const existing = useProxy(proxyId);
  if (proxyId && !existing) return null;
  return <Editor key={existing?.id ?? 'new'} existing={existing} {...props} />;
}

function Editor({ existing, ...props }: ModalProps & { existing: ReturnType<typeof useProxy> }) {
  const { t } = useTranslation();
  const format = useFormat();
  const { data: instances } = useInstances();
  // Saved settings reach running accounts at once, cutting what they have open.
  const running = (instances ?? [])
    .filter((view) => view.instance.proxyId === existing?.id && isActive(view.status.state))
    .map((view) => view.instance.name);
  const draft = useProxyDraft(existing, (proxy) => {
    props.onOpenChange(false);
    showToast({
      title: existing
        ? t('proxies.editor.saved', { name: proxy.name })
        : t('proxies.editor.created', { name: proxy.name }),
      tone: 'success',
    });
  });
  return (
    <Sheet
      {...props}
      title={
        existing
          ? t('proxies.editor.editTitle', { name: existing.name })
          : t('proxies.editor.createTitle')
      }
      isDismissable={!draft.hasInput}
      footer={(close) => (
        <>
          {running.length > 0 && (
            <p className={styles.warning}>
              <TriangleAlert aria-hidden="true" />
              <span>{t('proxies.editor.liveWarning', { accounts: format.list(running) })}</span>
            </p>
          )}
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button variant="primary" isPending={draft.isSaving} onPress={draft.save}>
            {existing ? t('proxies.editor.save') : t('proxies.editor.create')}
          </Button>
        </>
      )}
    >
      {/* The draft checks what is needed itself, so fields a pasted link folds away never block. */}
      <form
        noValidate
        onSubmit={(event) => {
          event.preventDefault();
          draft.save();
        }}
      >
        <ProxyFormFields draft={draft} autoFocus />
        <button type="submit" hidden />
      </form>
    </Sheet>
  );
}
