import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { InfoTip } from '@/ui/InfoTip';
import { NumberField } from '@/ui/NumberField';
import { SettingsRow } from '@/ui/SettingsGroup';
import { SettingsPart } from '@/ui/SettingsPart';
import styles from './AgyChatsPart.module.css';
import { AGY, agyStatusOf } from './agyModel';
import { keepAnswer } from './useAgySignIn';

const MOST = 12;

/** How many of its conversations have a program open at once, each of which takes memory. */
export function AgyChatsPart({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const client = useDaemon();
  const queryClient = useQueryClient();
  const showError = useErrorToast();
  const labelId = useId();
  const hintId = useId();
  const { id } = view.instance;
  const { chatLimit } = agyStatusOf(view);
  const limit = chatLimit?.limit ?? 0;
  /** What the person chose, until the background service has it. */
  const [chosen, setChosen] = useState<number | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: each word of the service's is newer
  useEffect(() => setChosen(null), [limit]);
  if (!chatLimit) return null;
  const { usual } = chatLimit;
  const shown = chosen ?? limit;

  const change = (next: number | null) => {
    if (next === shown) return;
    setChosen(next ?? usual);
    const before = queryClient
      .getQueryData<InstanceView[]>(queryKeys.instances)
      ?.find((each) => each.instance.id === id);
    client
      .call('provider.setChatLimit', {
        instance: id,
        provider: AGY,
        ...(next === null ? {} : { limit: next }),
      })
      .then((status) => keepAnswer(queryClient, before, status))
      .catch((reason: unknown) => {
        setChosen(null);
        showError(reason, { instanceId: id });
      });
  };
  return (
    <SettingsPart
      title={t('agy.account.chats.title')}
      info={
        <InfoTip label={t('agy.account.chats.whyLabel', { count: usual })}>
          <p>{t('agy.account.chats.why')}</p>
        </InfoTip>
      }
    >
      <SettingsRow
        label={t('agy.account.chats.label')}
        labelId={labelId}
        description={t('agy.account.chats.hint')}
        descriptionId={hintId}
      >
        <div className={styles.limit}>
          {shown !== usual && (
            <Button size="small" variant="plain" onPress={() => change(null)}>
              {t('agy.account.chats.usual', { count: usual })}
            </Button>
          )}
          <NumberField
            aria-labelledby={labelId}
            aria-describedby={hintId}
            className={styles.number}
            value={shown}
            minValue={1}
            maxValue={MOST}
            onChange={(next) => {
              if (Number.isInteger(next)) change(next === usual ? null : next);
            }}
          />
        </div>
      </SettingsRow>
    </SettingsPart>
  );
}
