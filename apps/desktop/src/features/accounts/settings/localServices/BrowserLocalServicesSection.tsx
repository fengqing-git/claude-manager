import { Ellipsis, Plus, Trash } from 'lucide-react';
import { useState } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { isOpenElsewhere } from '@/ipc/desktopApp';
import { toApiError } from '@/ipc/errors';
import type { BrowserLocalServiceTarget, InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem } from '@/ui/Menu';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';
import { AccountBrowserNotice } from '../../browser/AccountBrowserStatus';
import sections from '../sections.module.css';
import { BrowserLocalServiceForm } from './BrowserLocalServiceForm';
import styles from './localServices.module.css';
import { useBrowserLocalServices } from './useBrowserLocalServices';

const TARGETS: readonly BrowserLocalServiceTarget[] = ['guest', 'host'];

export function BrowserLocalServicesSection({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const services = useBrowserLocalServices(view.instance.id);
  const [adding, setAdding] = useState(false);
  const rules = services.rules.data ?? [];
  const pending = services.change.isPending;
  // Chrome shown by another Claude Manager is asked about in a dialog of its own.
  const opening = isOpenElsewhere(services.open.error) ? null : services.open.error;
  const error = services.change.error ?? opening ?? services.rules.error;
  const count = rules.length;
  const groupFooter = (target: BrowserLocalServiceTarget) =>
    target === 'guest' && view.status.state.kind !== 'running'
      ? t('browserLocalServices.guestStopped')
      : undefined;
  return (
    <div className={sections.section}>
      <p className={styles.introduction}>
        {t('browserLocalServices.description')}
        <span className={styles.hint}>{t('browserLocalServices.reconnectHint')}</span>
      </p>
      {services.rules.isPending ? (
        <SettingsGroup>
          <SettingsRow label={t('common.loading')} />
        </SettingsGroup>
      ) : services.rules.isError && services.rules.data === undefined ? null : (
        TARGETS.map((target) => {
          const entries = rules.filter((rule) => rule.target === target);
          return (
            <SettingsGroup
              key={target}
              title={t(`browserLocalServices.${target}`)}
              description={t(`browserLocalServices.${target}Description`)}
              footer={groupFooter(target)}
            >
              {entries.length === 0 && <SettingsRow label={t('browserLocalServices.empty')} />}
              {entries.map((rule) => {
                const menuLabel = t('browserLocalServices.ruleMenu', { url: rule.url });
                return (
                  <SettingsRow
                    key={rule.port}
                    label={<code className={styles.address}>{rule.url}</code>}
                    description={t(
                      rule.enabled
                        ? 'browserLocalServices.allowed'
                        : 'browserLocalServices.disabled',
                    )}
                  >
                    <Button
                      size="small"
                      isDisabled={
                        !rule.enabled ||
                        pending ||
                        services.open.isPending ||
                        (target === 'guest' && view.status.state.kind !== 'running')
                      }
                      onPress={() => services.open.mutate(rule)}
                    >
                      {t('browserLocalServices.open')}
                    </Button>
                    <Switch
                      aria-label={t('browserLocalServices.enableRule', { url: rule.url })}
                      isSelected={rule.enabled}
                      isDisabled={pending}
                      onChange={(enabled) =>
                        services.change.mutate({ kind: 'set', target, port: rule.port, enabled })
                      }
                    />
                    <MenuTrigger>
                      <IconButton
                        size="small"
                        label={menuLabel}
                        icon={<Ellipsis />}
                        isDisabled={pending}
                      />
                      <Menu aria-label={menuLabel} placement="bottom end">
                        <MenuItem
                          id="remove"
                          icon={<Trash />}
                          isDestructive
                          onAction={() =>
                            services.change.mutate({ kind: 'remove', target, port: rule.port })
                          }
                        >
                          {t('common.remove')}
                        </MenuItem>
                      </Menu>
                    </MenuTrigger>
                  </SettingsRow>
                );
              })}
            </SettingsGroup>
          );
        })
      )}
      {error && (
        <ErrorNotice
          error={toApiError(error)}
          instanceId={view.instance.id}
          title={services.rules.isError ? t('browserLocalServices.loadFailed') : undefined}
        />
      )}
      {services.rules.isError && (
        <div className={sections.groupActions}>
          <Button size="small" onPress={() => void services.rules.refetch()}>
            {t('common.retry')}
          </Button>
        </div>
      )}
      {services.open.data && <AccountBrowserNotice status={services.open.data} />}
      {adding ? (
        <BrowserLocalServiceForm
          rules={rules}
          pending={pending}
          onSave={(target, port) =>
            services.change.mutate(
              { kind: 'set', target, port, enabled: true },
              { onSuccess: () => setAdding(false) },
            )
          }
          onCancel={() => setAdding(false)}
        />
      ) : (
        <div className={sections.groupActions}>
          <Button
            size="small"
            icon={<Plus />}
            isDisabled={services.rules.isPending || Boolean(services.rules.error) || count >= 64}
            onPress={() => {
              services.change.reset();
              services.open.reset();
              setAdding(true);
            }}
          >
            {t('browserLocalServices.addTitle')}
          </Button>
          {count >= 64 && (
            <span className={sections.applyNote}>{t('browserLocalServices.limit')}</span>
          )}
        </div>
      )}
    </div>
  );
}
