import { type FormEvent, useId, useState } from 'react';
import { CheckboxGroup, Label, Text } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import {
  type CreatedDeveloperKey,
  DEVELOPER_KEY_SCOPES,
  type DeveloperKeyScope,
} from '@/ipc/types';
import { formatDate } from '@/lib/format';
import { Collapse } from '@/lib/motion/Collapse';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import { announce } from '@/ui/LiveRegion';
import { NumberField } from '@/ui/NumberField';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { TextField } from '@/ui/TextField';
import { characters } from '../apply/applicationDraft';
import { HintWithCount } from '../FieldCount';
import styles from './CreateKeySheet.module.css';
import {
  DAY_PRESETS,
  DEFAULT_DAYS,
  KEY_LIMITS,
  type KeyField,
  keyProblems,
  refusedKeyField,
  SCOPE_TEXT,
  toNewKey,
} from './keyDraft';
import { NewKeySecret } from './NewKeySecret';
import { useCreateKey } from './useDeveloperKeys';

const DAY = 86_400_000;

type Expiry = `${(typeof DAY_PRESETS)[number]}` | 'custom';

export interface CreateKeySheetProps extends ModalProps {
  member: string;
}

/**
 * Names a new key, chooses what it may do and for how long, then shows the key once in the same
 * sheet. The key lives only in this sheet's state: closing the sheet, which asks nothing, is the
 * end of it here.
 */
export function CreateKeySheet({ member, ...props }: CreateKeySheetProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const scopesLabel = useId();
  const expiryLabel = useId();
  const expiryNote = useId();
  const { create, isPending, error, clearError } = useCreateKey(member);
  const [created, setCreated] = useState<CreatedDeveloperKey | null>(null);
  const [name, setName] = useState('');
  /** Typed in and then left: only then does an empty name say so. */
  const [nameTouched, setNameTouched] = useState({ edited: false, left: false });
  const [scopes, setScopes] = useState<DeveloperKeyScope[]>([]);
  const [expiry, setExpiry] = useState<Expiry>(`${DEFAULT_DAYS}`);
  const [customDays, setCustomDays] = useState(DEFAULT_DAYS);

  const days = expiry === 'custom' ? customDays : Number(expiry);
  const draft = { name, scopes, days };
  const problems = keyProblems(draft);
  const isValid = Object.keys(problems).length === 0;
  const refused = error ? refusedKeyField(error) : null;
  const isPristine = name === '' && scopes.length === 0 && expiry === `${DEFAULT_DAYS}`;

  const submit = async (event?: FormEvent) => {
    event?.preventDefault();
    if (!isValid || isPending) return;
    const made = await create(toNewKey(draft));
    if (made) {
      setCreated(made);
      announce(t('developer.keys.secret.title'));
    }
  };

  /** Changing what the store refused takes its refusal back. */
  const changed = (field: KeyField) => {
    if (refused === field) clearError();
  };

  const refusal = t('developer.keys.sheet.refused');
  const nameMessage =
    refused === 'name'
      ? refusal
      : problems.name === 'tooLong'
        ? t('developer.keys.sheet.nameTooLong', { limit: KEY_LIMITS.name })
        : problems.name === 'empty' && nameTouched.edited && nameTouched.left
          ? t('developer.keys.sheet.nameEmpty')
          : undefined;
  const daysMessage =
    refused === 'expiresInDays'
      ? refusal
      : problems.expiresInDays
        ? t('developer.keys.sheet.daysRange', { max: KEY_LIMITS.days })
        : undefined;

  return (
    <Sheet
      {...props}
      size="medium"
      title={created ? t('developer.keys.secret.title') : t('developer.keys.sheet.title')}
      description={
        created ? t('developer.keys.secret.description') : t('developer.keys.sheet.description')
      }
      // Once made, a stray click outside must not lose the key; 完成, Esc and × close at once.
      isDismissable={created ? false : isPristine}
      isClosable={!isPending}
      footer={(close) =>
        created ? (
          <Button variant="primary" onPress={close}>
            {t('common.done')}
          </Button>
        ) : (
          <>
            <Button isDisabled={isPending} onPress={close}>
              {t('common.cancel')}
            </Button>
            <Button
              variant="primary"
              isDisabled={!isValid}
              isPending={isPending}
              onPress={() => void submit()}
            >
              {t('developer.keys.sheet.create')}
            </Button>
          </>
        )
      }
    >
      {created ? (
        <NewKeySecret created={created} />
      ) : (
        <form className={styles.form} onSubmit={(event) => void submit(event)} noValidate>
          <TextField
            label={t('developer.keys.sheet.name')}
            value={name}
            onChange={(next) => {
              setName(next);
              setNameTouched((touched) => ({ ...touched, edited: true }));
              changed('name');
            }}
            onBlur={() => setNameTouched((touched) => ({ ...touched, left: true }))}
            isReadOnly={isPending}
            errorMessage={nameMessage}
            isInvalid={nameMessage !== undefined}
            description={
              <HintWithCount
                hint={t('developer.keys.sheet.nameHint')}
                count={characters(name)}
                limit={KEY_LIMITS.name}
              />
            }
            spellCheck="false"
            autoFocus
          />

          <CheckboxGroup
            className={styles.field}
            value={scopes}
            onChange={(next) => {
              setScopes(DEVELOPER_KEY_SCOPES.filter((scope) => next.includes(scope)));
              changed('scopes');
            }}
            isReadOnly={isPending}
            isInvalid={refused === 'scopes'}
            aria-labelledby={scopesLabel}
          >
            <Label id={scopesLabel} className={styles.label}>
              {t('developer.keys.sheet.scopes')}
            </Label>
            <div className={styles.scopes}>
              {DEVELOPER_KEY_SCOPES.map((scope) => (
                <Checkbox
                  key={scope}
                  value={scope}
                  className={styles.scope}
                  description={t(`developer.keys.scope.${SCOPE_TEXT[scope]}.description`)}
                >
                  {t(`developer.keys.scope.${SCOPE_TEXT[scope]}.label`)}
                </Checkbox>
              ))}
            </div>
            <Text
              slot="description"
              className={styles.help}
              data-invalid={refused === 'scopes' || undefined}
            >
              {refused === 'scopes' ? refusal : t('developer.keys.sheet.scopesHint')}
            </Text>
          </CheckboxGroup>

          <div className={styles.field}>
            <span id={expiryLabel} className={styles.label}>
              {t('developer.keys.sheet.expiry')}
            </span>
            <SegmentedControl
              aria-labelledby={expiryLabel}
              aria-describedby={expiryNote}
              segments={[
                ...DAY_PRESETS.map((preset) => ({
                  id: `${preset}` as const,
                  label: t('developer.keys.sheet.days', { days: preset }),
                })),
                { id: 'custom' as const, label: t('developer.keys.sheet.custom') },
              ]}
              value={expiry}
              onChange={(next) => {
                setExpiry(next);
                changed('expiresInDays');
              }}
              isDisabled={isPending}
            />
            <Collapse isOpen={expiry === 'custom'}>
              {expiry === 'custom' && (
                <NumberField
                  className={styles.customDays}
                  label={t('developer.keys.sheet.customDays')}
                  value={customDays}
                  minValue={1}
                  maxValue={KEY_LIMITS.days}
                  step={1}
                  formatOptions={{ maximumFractionDigits: 0, useGrouping: false }}
                  onChange={(next) => {
                    setCustomDays(next);
                    changed('expiresInDays');
                  }}
                  isReadOnly={isPending}
                  errorMessage={daysMessage}
                  isInvalid={daysMessage !== undefined}
                  description={t('developer.keys.sheet.customHint', { max: KEY_LIMITS.days })}
                />
              )}
            </Collapse>
            <p id={expiryNote} className={styles.help} aria-live="polite">
              {problems.expiresInDays
                ? null
                : t('developer.keys.sheet.expiresOn', {
                    date: formatDate(Date.now() + days * DAY, format.locale),
                  })}
            </p>
          </div>

          <Collapse isOpen={error !== null && refused === null} gap="18px">
            {error && refused === null && <ErrorNotice error={error} />}
          </Collapse>
          <button type="submit" hidden />
        </form>
      )}
    </Sheet>
  );
}
