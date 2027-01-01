import { Plus } from 'lucide-react';
import { type ComponentType, useId } from 'react';
import { useTranslation } from 'react-i18next';
import { AboutAgy } from '@/features/agyAccount/AboutAgy';
import { useSupportedProviders } from '@/features/claudeChat/engine/useSupportedProviders';
import { providerName, providersOf } from '@/features/claudeChat/provider';
import { AboutCodex } from '@/features/codexAccount/AboutCodex';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useInstanceMutation } from '@/ipc/mutations';
import type { InstanceView, Provider } from '@/ipc/types';
import { Button } from '@/ui/Button';
import styles from './AddProviders.module.css';

/** What is worth knowing of one before it is added, beyond whose it is. */
const ABOUT: Partial<Record<Provider, ComponentType>> = {
  codex: AboutCodex,
  antigravity: AboutAgy,
};

/** Those the account does not have and the background service can run. */
function useMissingProviders({ instance }: InstanceView): readonly Provider[] {
  const there = providersOf(instance);
  return useSupportedProviders().filter((provider) => !there.includes(provider));
}

/** 「再裝一家」, one quiet line for each agent the account could have as well, and adding it. */
export function AddProviders({
  view,
  onAdded,
}: {
  view: InstanceView;
  onAdded: (provider: Provider) => void;
}) {
  const { t } = useTranslation();
  const titleId = useId();
  const missing = useMissingProviders(view);
  const add = useInstanceMutation('instance.addProvider', {
    onSuccess: (_, { provider }) => onAdded(provider),
  });
  const { id } = view.instance;
  const adding = add.isPending ? add.variables.provider : null;
  const [first, ...others] = missing;
  if (!first) return null;
  const line = (provider: Provider) => {
    const About = ABOUT[provider];
    const words = {
      name: providerName(provider),
      about: t(`accountSettings.provider.about.${provider}`),
    };
    return (
      <p className={styles.names}>
        {t('accountSettings.provider.add.one', words)}
        {About && <About />}
      </p>
    );
  };
  const button = (provider: Provider) => (
    <Button
      size="small"
      isPending={adding === provider}
      isDisabled={adding !== null && adding !== provider}
      onPress={() => add.mutate({ instance: id, provider })}
    >
      {t('accountSettings.provider.add.button', { name: providerName(provider) })}
    </Button>
  );
  const isOne = others.length === 0;
  return (
    <section className={styles.add} data-several={!isOne || undefined} aria-labelledby={titleId}>
      <span className={styles.slot} aria-hidden="true">
        <Plus />
      </span>
      <div className={styles.words}>
        <h2 id={titleId} className={styles.title}>
          {t('accountSettings.provider.add.title')}
        </h2>
        {isOne ? (
          line(first)
        ) : (
          <ul className={styles.several}>
            {missing.map((provider) => (
              <li key={provider}>
                {line(provider)}
                {button(provider)}
              </li>
            ))}
          </ul>
        )}
      </div>
      {isOne && button(first)}
      {add.error && (
        <div className={styles.error}>
          <ErrorNotice error={toApiError(add.error)} instanceId={id} />
        </div>
      )}
    </section>
  );
}
