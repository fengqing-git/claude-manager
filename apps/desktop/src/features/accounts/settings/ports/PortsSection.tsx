import { ArrowRight, Ellipsis, Pencil, Plus, Trash } from 'lucide-react';
import { useState } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import type { InstanceView, PortForward } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem } from '@/ui/Menu';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { StatusDot } from '@/ui/StatusDot';
import { Switch } from '@/ui/Switch';
import sections from '../sections.module.css';
import { type PortDraft, PortForwardForm } from './PortForwardForm';
import styles from './ports.module.css';
import { usePortForwards } from './usePortForwards';

const LOCALHOST = '127.0.0.1';

/** Ports on this computer that lead to services in the account's Linux. */
export function PortsSection({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const ports = usePortForwards();
  const [editing, setEditing] = useState<PortForward | 'new' | null>(null);
  const rules = (ports.rules.data ?? []).filter((rule) => rule.instanceId === view.instance.id);
  const pending = ports.add.isPending || ports.update.isPending || ports.remove.isPending;
  const error = ports.add.error ?? ports.update.error ?? ports.remove.error ?? ports.rules.error;
  const reason = error ? toApiError(error).params?.reason : undefined;
  const reasonText = (code: string) =>
    t(`ports.errors.${code}`, { defaultValue: t('ports.errors.bind_failed') });
  const save = (draft: PortDraft) => {
    const done = { onSuccess: () => setEditing(null) };
    if (editing && editing !== 'new')
      ports.update.mutate({ id: editing.id, ...draft, enabled: editing.enabled }, done);
    else ports.add.mutate({ instance: view.instance.id, ...draft, enabled: true }, done);
  };
  const startEditing = (target: PortForward | 'new') => {
    ports.add.reset();
    ports.update.reset();
    ports.remove.reset();
    setEditing(target);
  };

  return (
    <div className={sections.section}>
      <SettingsGroup>
        {ports.rules.isPending && (
          <SettingsRow label={<span className={sections.empty}>{t('common.loading')}</span>} />
        )}
        {!ports.rules.isPending && rules.length === 0 && (
          <SettingsRow label={t('ports.empty')} description={t('ports.emptyDescription')} />
        )}
        {rules.map((rule) => {
          const menuLabel = t('ports.ruleMenu', { port: rule.hostPort });
          return (
            <SettingsRow
              key={rule.id}
              label={
                <span className={styles.route}>
                  <code>
                    {rule.bindAddress}:{rule.hostPort}
                  </code>
                  <ArrowRight aria-hidden="true" />
                  <code>{t('ports.guestTarget', { port: rule.guestPort })}</code>
                </span>
              }
              description={
                <span className={styles.state} role="status">
                  <StatusDot
                    tone={
                      rule.state === 'listening' ? 'ok' : rule.state === 'error' ? 'danger' : 'off'
                    }
                  />
                  <span data-tone={rule.state === 'error' ? 'danger' : undefined}>
                    {t(`ports.states.${rule.state}`)}
                    {rule.error && ` · ${reasonText(rule.error)}`}
                  </span>
                  <span className={styles.scope}>
                    {t(rule.bindAddress === LOCALHOST ? 'ports.localBadge' : 'ports.lanBadge')}
                  </span>
                </span>
              }
            >
              <Switch
                aria-label={t('ports.enableRule', { port: rule.hostPort })}
                isSelected={rule.enabled}
                isDisabled={pending}
                onChange={(enabled) =>
                  ports.update.mutate({
                    id: rule.id,
                    bindAddress: rule.bindAddress,
                    hostPort: rule.hostPort,
                    guestPort: rule.guestPort,
                    enabled,
                  })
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
                  <MenuItem id="edit" icon={<Pencil />} onAction={() => startEditing(rule)}>
                    {t('ports.edit')}
                  </MenuItem>
                  <MenuItem
                    id="remove"
                    icon={<Trash />}
                    isDestructive
                    onAction={() => ports.remove.mutate(rule.id)}
                  >
                    {t('common.remove')}
                  </MenuItem>
                </Menu>
              </MenuTrigger>
            </SettingsRow>
          );
        })}
      </SettingsGroup>
      {error && (
        <ErrorNotice
          error={toApiError(error)}
          instanceId={view.instance.id}
          title={reason ? reasonText(reason) : undefined}
        />
      )}
      {editing ? (
        <PortForwardForm
          key={editing === 'new' ? 'new' : editing.id}
          rule={editing === 'new' ? undefined : editing}
          interfaces={ports.interfaces.data ?? []}
          interfacesFailed={Boolean(ports.interfaces.error)}
          pending={pending}
          onSave={save}
          onCancel={() => setEditing(null)}
        />
      ) : (
        <div className={sections.groupActions}>
          <Button size="small" icon={<Plus />} onPress={() => startEditing('new')}>
            {t('ports.addTitle')}
          </Button>
        </div>
      )}
    </div>
  );
}
