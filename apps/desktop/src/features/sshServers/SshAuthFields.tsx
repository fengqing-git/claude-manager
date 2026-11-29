import { FileKey2, KeyRound, X } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import { Collapse } from '@/lib/motion/Collapse';
import { tildePath } from '@/lib/paths';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { CopyButton } from '@/ui/CopyButton';
import { IconButton } from '@/ui/IconButton';
import { SecureField } from '@/ui/SecureField';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { TextArea } from '@/ui/TextArea';
import styles from './SshServerEditor.module.css';
import { algorithmLabel } from './sshServer';
import type { AuthChoice, SshServerDraft } from './useSshServerDraft';

/** A public key to put in `authorized_keys`, with a button that copies it whole. */
export function PublicKeyBox({ publicKey }: { publicKey: string }) {
  const { t } = useTranslation();
  const host = useHost();
  return (
    <div className={styles.publicKey}>
      <code className={`${styles.publicKeyText} selectable`}>{publicKey}</code>
      <CopyButton
        size="small"
        showLabel
        label={t('sshServers.editor.copyPublicKey')}
        onCopy={() => host.copyText(publicKey)}
      />
    </div>
  );
}

/** How the daemon signs in: a key it makes and installs, a key the person has, or a password. */
export function SshAuthFields({ draft }: { draft: SshServerDraft }) {
  const { t } = useTranslation();
  const labelId = useId();
  const windows = isWindows();
  const { values, errors, existing } = draft;
  const savedKey = existing?.auth.kind === 'key' ? existing.auth : null;

  return (
    <div className={styles.section}>
      <span id={labelId} className={styles.sectionLabel}>
        {t('sshServers.editor.auth')}
      </span>
      <SegmentedControl<AuthChoice>
        aria-labelledby={labelId}
        className={styles.segmented}
        value={values.authChoice}
        onChange={draft.setAuthChoice}
        segments={[
          { id: 'generate', label: t('sshServers.editor.authGenerate') },
          { id: 'key', label: t('sshServers.editor.authKey') },
          { id: 'password', label: t('sshServers.editor.authPassword') },
        ]}
      />
      <Collapse isOpen={values.authChoice === 'generate'} gap="10px" className={styles.authPanel}>
        <>
          {draft.keepsGenerated && savedKey && (
            <div className={styles.field}>
              <span className={styles.fieldLabel}>{t('sshServers.editor.publicKey')}</span>
              <PublicKeyBox publicKey={savedKey.publicKey} />
            </div>
          )}
          <SecureField
            label={t('sshServers.editor.installPassword')}
            placeholder={t('common.optional')}
            value={values.installPassword}
            onChange={draft.setInstallPassword}
            description={t(
              draft.keepsGenerated
                ? 'sshServers.editor.installHint'
                : 'sshServers.editor.generateHint',
            )}
          />
        </>
      </Collapse>
      <Collapse isOpen={values.authChoice === 'key'} gap="10px" className={styles.authPanel}>
        <>
          {savedKey && savedKey.origin === 'imported' && draft.keepsKey && (
            <div className={styles.savedKey}>
              <KeyRound aria-hidden="true" />
              <span className={styles.savedKeyLabel}>{t('sshServers.editor.currentKey')}</span>
              <span className={styles.algorithm}>{algorithmLabel(savedKey.algorithm)}</span>
              <code className={`${styles.fingerprint} selectable`}>{savedKey.fingerprint}</code>
            </div>
          )}
          <div className={styles.field}>
            <span className={styles.fieldLabel}>{t('sshServers.editor.keyFile')}</span>
            {values.keyFile ? (
              <div className={styles.keyFile}>
                <FileKey2 aria-hidden="true" />
                <code className={styles.keyFilePath} title={values.keyFile}>
                  {tildePath(values.keyFile)}
                </code>
                <Button size="small" onPress={() => void draft.chooseKeyFile()}>
                  {t('sshServers.editor.changeKeyFile')}
                </Button>
                <IconButton
                  size="small"
                  icon={<X />}
                  label={t('sshServers.editor.removeKeyFile')}
                  onPress={draft.clearKeyFile}
                />
              </div>
            ) : (
              <div>
                <Button icon={<FileKey2 />} onPress={() => void draft.chooseKeyFile()}>
                  {t('sshServers.editor.chooseKeyFile')}
                </Button>
              </div>
            )}
          </div>
          {!values.keyFile && (
            <TextArea
              label={t('sshServers.editor.pasteKey')}
              placeholder={t('sshServers.editor.pasteKeyPlaceholder')}
              value={values.keyText}
              onChange={draft.setKeyText}
              rows={4}
              isMono
              autoComplete="off"
              spellCheck="false"
              description={
                draft.keepsKey
                  ? t(
                      windows
                        ? 'sshServers.editor.windows.keyKeepHint'
                        : 'sshServers.editor.keyKeepHint',
                    )
                  : undefined
              }
              errorMessage={errors.key}
            />
          )}
          {values.keyFile && errors.key && <p className={styles.error}>{errors.key}</p>}
          <SecureField
            label={t('sshServers.editor.passphrase')}
            placeholder={t('common.optional')}
            value={values.passphrase}
            onChange={draft.setPassphrase}
            errorMessage={errors.passphrase}
          />
        </>
      </Collapse>
      <Collapse isOpen={values.authChoice === 'password'} gap="10px" className={styles.authPanel}>
        <SecureField
          label={t('sshServers.editor.password')}
          placeholder={
            draft.keepsPassword
              ? t(
                  windows
                    ? 'sshServers.editor.windows.passwordKeepHint'
                    : 'sshServers.editor.passwordKeepHint',
                )
              : undefined
          }
          value={values.password}
          onChange={draft.setPassword}
          errorMessage={errors.password}
        />
      </Collapse>
    </div>
  );
}
