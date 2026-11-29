import { RefreshCw, TriangleAlert } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useSshActivity, useSshServer } from '@/ipc/queries';
import type { SshServer, SshServerId } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { TextArea } from '@/ui/TextArea';
import { TextField } from '@/ui/TextField';
import { showToast } from '@/ui/Toast';
import { HostKeyCard } from './HostKeyCard';
import { PasteCommandField } from './PasteCommandField';
import { PublicKeyPanel } from './PublicKeyPanel';
import { SshAccessGroup } from './SshAccessGroup';
import { SshAuthFields } from './SshAuthFields';
import { SshRouteFields } from './SshRouteFields';
import styles from './SshServerEditor.module.css';
import { SshTestOutcome } from './SshTestOutcome';
import { useSshServerDraft } from './useSshServerDraft';

export interface SshServerEditorSheetProps extends ModalProps {
  serverId?: SshServerId;
}

/** Adds an SSH server, or edits one; nothing is saved until the person says so. */
export function SshServerEditorSheet({ serverId, ...props }: SshServerEditorSheetProps) {
  const existing = useSshServer(serverId);
  if (serverId && !existing) return null;
  return <Editor key={existing?.id ?? 'new'} existing={existing} {...props} />;
}

function Editor({ existing, ...props }: ModalProps & { existing: SshServer | undefined }) {
  const { t } = useTranslation();
  const { data: activity } = useSshActivity();
  // A new server whose generated key nobody installed: its public key to copy comes next.
  const [created, setCreated] = useState<SshServer | null>(null);
  const draft = useSshServerDraft(existing, (server, outcome) => {
    if (outcome.showPublicKey) {
      setCreated(server);
      return;
    }
    props.onOpenChange(false);
    showToast({
      title: outcome.installed
        ? t('sshServers.editor.installed', { name: server.name })
        : existing
          ? t('sshServers.editor.saved', { name: server.name })
          : t('sshServers.editor.created', { name: server.name }),
      tone: 'success',
    });
  });

  if (created) {
    return <PublicKeyPanel server={created} {...props} />;
  }

  const { values, errors } = draft;
  const pending = draft.pendingHostKey;
  const connections = existing
    ? (activity?.find((entry) => entry.server === existing.id)?.connections ?? 0)
    : 0;
  const portText = Number.isFinite(values.port) && values.port > 0 ? String(values.port) : '';

  return (
    <Sheet
      {...props}
      title={
        existing
          ? t('sshServers.editor.editTitle', { name: existing.name })
          : t('sshServers.editor.createTitle')
      }
      isDismissable={!draft.isDirty}
      footer={(close) => (
        <>
          {connections > 0 && (
            <p className={styles.warning}>
              <TriangleAlert aria-hidden="true" />
              <span>{t('sshServers.editor.liveWarning')}</span>
            </p>
          )}
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button variant="primary" isPending={draft.isSaving} onPress={draft.save}>
            {existing ? t('sshServers.editor.save') : t('sshServers.editor.create')}
          </Button>
        </>
      )}
    >
      <form
        className={styles.form}
        onSubmit={(event) => {
          event.preventDefault();
          draft.save();
        }}
      >
        {errors.general && <ErrorNotice error={errors.general} />}
        {!existing && (
          <div className={styles.paste}>
            <PasteCommandField onApply={draft.applyPaste} autoFocus />
          </div>
        )}
        <TextField
          label={t('sshServers.editor.name')}
          placeholder={t('sshServers.editor.namePlaceholder')}
          value={values.name}
          onChange={draft.setName}
          errorMessage={errors.name}
          autoFocus={Boolean(existing)}
          autoComplete="off"
          spellCheck="false"
          isRequired
        />
        <div className={styles.address}>
          <TextField
            label={t('sshServers.editor.host')}
            placeholder={t('sshServers.editor.hostPlaceholder')}
            value={values.host}
            onChange={draft.setHost}
            errorMessage={errors.host}
            isMono
            autoComplete="off"
            spellCheck="false"
            isRequired
          />
          <TextField
            label={t('sshServers.editor.port')}
            value={portText}
            onChange={(text) => draft.setPort(Number(text.replace(/\D/g, '').slice(0, 5)) || 0)}
            inputMode="numeric"
            errorMessage={errors.port}
            isMono
            isRequired
          />
        </div>
        <TextField
          label={t('sshServers.editor.user')}
          placeholder={t('sshServers.editor.userPlaceholder')}
          value={values.user}
          onChange={draft.setUser}
          errorMessage={errors.user}
          isMono
          autoComplete="off"
          spellCheck="false"
          isRequired
        />
        <TextArea
          label={t('sshServers.editor.note')}
          placeholder={t('sshServers.editor.notePlaceholder')}
          value={values.note}
          onChange={draft.setNote}
          errorMessage={errors.note}
          rows={2}
        />
        <SshAuthFields draft={draft} />
        <SshRouteFields draft={draft} />
        <div className={styles.section}>
          <SshAccessGroup value={values.accounts} onChange={draft.setAccounts} />
        </div>
        <div className={styles.test}>
          <div className={styles.testRow}>
            <Button icon={<RefreshCw />} isPending={draft.isTesting} onPress={draft.test}>
              {t('sshServers.editor.test')}
            </Button>
          </div>
          {pending && (
            <>
              {draft.savePending && (
                <p className={styles.quiet}>{t('sshServers.editor.trustFirst')}</p>
              )}
              <HostKeyCard
                key={pending.key}
                presented={pending}
                previous={existing?.hostKey}
                isPending={draft.isTrusting || draft.isSaving}
                onTrust={() => void draft.trust()}
                onCancel={draft.cancelTrust}
              />
            </>
          )}
          {!pending && draft.testResult && !draft.isTesting && (
            <SshTestOutcome
              result={draft.testResult}
              isKeyNotInstalled={values.authChoice === 'generate' && !values.installPassword}
            />
          )}
        </div>
        <button type="submit" hidden />
      </form>
    </Sheet>
  );
}
