import { CircleDollarSign, Gauge, SquareTerminal } from 'lucide-react';
import { type FormEvent, type KeyboardEvent, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { describeAccountError } from '@/features/accounts/hiddenProxy';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { currentLanguage } from '@/i18n';
import type { ApiError, InstanceView } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { Button } from '@/ui/Button';
import { announce } from '@/ui/LiveRegion';
import { SecureField } from '@/ui/SecureField';
import { TextField } from '@/ui/TextField';
import { showToast } from '@/ui/Toast';
import styles from './AgyKeyForm.module.css';
import { agyStatusOf } from './agyModel';
import { addressProblem, keyProblem, readAddress } from './apiKey';
import type { AgySignInFlow } from './useAgySignIn';
import { useUnfoldedInSight } from './useUnfoldedInSight';

const FACTS = [
  { id: 'pays', Icon: CircleDollarSign },
  { id: 'limit', Icon: Gauge },
  { id: 'readable', Icon: SquareTerminal },
] as const;

/** The field an answer turned down, where it says which. */
const fieldOf = (error: ApiError | null) =>
  error?.code === 'invalid_request' ? error.params?.field : undefined;

/**
 * Pasting an API key, with what to know of it first, and an address of one's own for it to go to.
 * It goes one way only: once it is stored it is gone from here, and never comes back.
 */
export function AgyKeyForm({
  view,
  signIn,
  onStored,
  onCancel,
}: {
  view: InstanceView;
  signIn: AgySignInFlow;
  onStored: () => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const [key, setKey] = useState('');
  const [address, setAddress] = useState('');
  const [isChecked, setChecked] = useState(false);
  const [error, setError] = useState<ApiError | null>(null);
  const form = useRef<HTMLFormElement>(null);
  const keyField = useRef<HTMLInputElement>(null);
  const addressField = useRef<HTMLInputElement>(null);
  // It may be closed over a key that is on its way, which nothing calls back.
  const isHere = useRef(false);
  useEffect(() => {
    isHere.current = true;
    return () => {
      isHere.current = false;
    };
  }, []);
  useUnfoldedInSight(form);
  const isLinuxOff = view.status.state.kind !== 'running';
  const { signIn: known } = agyStatusOf(view);
  const hostBefore = known.kind === 'apiKey' ? known.host : undefined;

  const refused = fieldOf(error);
  const problem = isChecked ? keyProblem(key) : null;
  const wrongKey = problem ?? (refused === 'key' ? 'characters' : null);
  const read = readAddress(address);
  const wrongAddress =
    (isChecked && addressProblem(address)) || (refused === 'baseUrl' ? 'notAddress' : null);

  const save = async () => {
    setChecked(true);
    setError(null);
    if (keyProblem(key) !== null) return keyField.current?.focus();
    if (read && 'problem' in read) return addressField.current?.focus();
    const failure = await signIn.saveKey(key.trim(), read?.url ?? null);
    if (failure) {
      if (isHere.current) return setError(failure);
      const { title, hint } = describeAccountError(failure, view, currentLanguage());
      showToast({
        title: t('agy.account.key.notSaved'),
        description: `${title}${currentLanguage() === 'en' ? '. ' : '。'}${hint}`,
        tone: 'error',
      });
      return;
    }
    setKey('');
    announce(t('agy.account.key.saved'));
    onStored();
  };
  const leave = (event: KeyboardEvent) => {
    if (event.key !== 'Escape' || isComposing(event)) return;
    // Else what is around it would close as well, with a key on its way unseen.
    event.stopPropagation();
    if (!signIn.isSavingKey) onCancel();
  };

  const goesTo =
    read && 'host' in read
      ? t('agy.account.key.addressTo', { host: read.host })
      : hostBefore && !address
        ? t('agy.account.key.addressBefore', { host: hostBefore })
        : t('agy.account.key.addressEmpty');
  return (
    <form
      ref={form}
      className={styles.form}
      onKeyDown={leave}
      onSubmit={(event: FormEvent) => {
        event.preventDefault();
        if (!signIn.isSavingKey) void save();
      }}
    >
      <ul className={styles.facts} aria-label={t('agy.account.key.before.label')}>
        {FACTS.map(({ id, Icon }) => (
          <li key={id}>
            <Icon aria-hidden="true" />
            <span>{t(`agy.account.key.before.${id}`)}</span>
          </li>
        ))}
      </ul>
      <SecureField
        label={t('agy.account.key.label')}
        description={t('agy.account.key.where')}
        inputRef={keyField}
        autoFocus
        isMono
        placeholder={t('agy.account.key.placeholder')}
        value={key}
        onChange={(text) => {
          setKey(text);
          setError(null);
        }}
        isReadOnly={signIn.isSavingKey}
        errorMessage={wrongKey ? t(`agy.account.key.problems.${wrongKey}`) : undefined}
      />
      <TextField
        label={t('agy.account.key.address')}
        description={goesTo}
        inputRef={addressField}
        isMono
        type="url"
        inputMode="url"
        autoComplete="off"
        autoCorrect="off"
        spellCheck="false"
        placeholder="https://"
        value={address}
        onChange={(text) => {
          setAddress(text);
          setError(null);
        }}
        isReadOnly={signIn.isSavingKey}
        errorMessage={
          wrongAddress ? t(`agy.account.key.addressProblems.${wrongAddress}`) : undefined
        }
      />
      <Collapse isOpen={error !== null && refused === undefined} gap="12px">
        {error && (
          <div role="alert">
            <ErrorNotice
              error={error}
              title={t('agy.account.key.notSaved')}
              instanceId={view.instance.id}
            />
          </div>
        )}
      </Collapse>
      <div className={styles.actions}>
        {isLinuxOff && <p className={styles.note}>{t('agy.account.key.startsFirst')}</p>}
        <Button size="small" isDisabled={signIn.isSavingKey} onPress={onCancel}>
          {t('common.cancel')}
        </Button>
        <Button size="small" variant="primary" type="submit" isPending={signIn.isSavingKey}>
          {t('agy.account.key.save')}
        </Button>
      </div>
    </form>
  );
}
