import { Plus, Smartphone } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import shared from '@/features/settings/sections/settings.module.css';
import { toApiError } from '@/ipc/errors';
import type { PairedPhone, RemoteStatus } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { AddPhoneSheet } from './AddPhoneSheet';
import { PhoneNotices } from './PhoneNotices';
import styles from './PhoneRemoteSettings.module.css';
import { PhoneRow } from './PhoneRow';
import { PhoneSheet } from './PhoneSheet';
import { RemoteSwitchRow } from './RemoteSwitchRow';
import { RemovePhoneDialog } from './RemovePhoneDialog';
import { useRemoteActions } from './useRemoteActions';
import { useRemoteStatus } from './useRemoteStatus';

type Opened = { kind: 'phone'; id: string; renaming: boolean } | { kind: 'remove'; id: string };

/**
 * 「設定 › 手機」: phone remote control on or off with how its connection is doing, the paired
 * phones, and adding one by QR code. A phone that asks to pair while no sheet is open (from the
 * menu bar) opens the sheet on its request.
 */
export function PhoneRemoteSettings() {
  const { t } = useTranslation();
  const query = useRemoteStatus();
  const actions = useRemoteActions();
  const { data: status } = query;

  if (!status) {
    return (
      <div className={shared.stack}>
        {query.error ? (
          <ErrorNotice
            error={toApiError(query.error)}
            title={t('settings.phone.loadFailed')}
            extraActions={[
              { id: 'retry', label: t('common.retry'), onPress: () => void query.refetch() },
            ]}
          />
        ) : (
          <SettingsGroup>
            <SettingsRow label={t('settings.phone.remote')} aria-busy="true">
              <span className={shared.placeholder} data-size="switch" />
              <span className="visually-hidden" role="status">
                {t('common.loading')}
              </span>
            </SettingsRow>
          </SettingsGroup>
        )}
      </div>
    );
  }
  return <Loaded status={status} actions={actions} />;
}

function Loaded({
  status,
  actions,
}: {
  status: RemoteStatus;
  actions: ReturnType<typeof useRemoteActions>;
}) {
  const { t } = useTranslation();
  const now = useNow(30_000);
  const [isAdding, setAdding] = useState(false);
  const [opened, setOpened] = useState<Opened | null>(null);
  const answered = useRef(false);
  const { phones, pairing } = status;

  // Phones paired later open into place; removed ones fold away.
  const motion = useListMotion(phones, (phone) => phone.id);

  // A request no sheet shows yet opens the sheet on it, once per request.
  const isAsking = pairing?.state === 'requested';
  useEffect(() => {
    if (!isAsking) answered.current = false;
    else if (!answered.current && !isAdding) setAdding(true);
  }, [isAsking, isAdding]);

  const openedPhone = opened ? phones.find((phone) => phone.id === opened.id) : undefined;
  const close = () => setOpened(null);
  const open = (phone: PairedPhone) => setOpened({ kind: 'phone', id: phone.id, renaming: false });

  return (
    <div className={shared.stack}>
      <SettingsGroup>
        <RemoteSwitchRow status={status} actions={actions} />
      </SettingsGroup>

      <PhoneNotices notices={status.notices ?? []} now={now} />

      <Collapse isOpen={motion.entries.length > 0 || status.isEnabled} gap="20px">
        <div {...motion.listProps}>
          {motion.entries.length > 0 ? (
            <SettingsGroup
              title={t('settings.phone.phones')}
              asList
              footer={
                status.isEnabled ? (
                  // The daemon says when there are too many (`phone_limit_reached`); the sheet shows it.
                  <span className={styles.footer}>
                    <Button size="small" icon={<Plus />} onPress={() => setAdding(true)}>
                      {t('settings.phone.add')}
                    </Button>
                  </span>
                ) : undefined
              }
            >
              {motion.entries.map(({ item: phone, ...entry }) => (
                <PhoneRow
                  key={entry.key}
                  phone={phone}
                  now={now}
                  motion={motion.rowProps({ item: phone, ...entry })}
                  onOpen={open}
                  onRename={(target) => setOpened({ kind: 'phone', id: target.id, renaming: true })}
                  onRemove={(target) => setOpened({ kind: 'remove', id: target.id })}
                />
              ))}
            </SettingsGroup>
          ) : (
            status.isEnabled && (
              <SettingsGroup title={t('settings.phone.phones')}>
                <SettingsRow>
                  <EmptyState
                    className={styles.empty}
                    headingLevel={3}
                    icon={<Smartphone />}
                    title={t('settings.phone.empty')}
                    description={t('settings.phone.emptyBody')}
                    actions={
                      <Button variant="primary" icon={<Plus />} onPress={() => setAdding(true)}>
                        {t('settings.phone.add')}
                      </Button>
                    }
                  />
                </SettingsRow>
              </SettingsGroup>
            )
          )}
        </div>
      </Collapse>

      {isAdding && (
        <AddPhoneSheet
          isOpen
          initial={pairing}
          notices={status.notices}
          onOpenChange={(isOpen) => {
            if (isOpen) return;
            answered.current = true;
            setAdding(false);
          }}
        />
      )}
      {opened?.kind === 'phone' && openedPhone && (
        <PhoneSheet
          isOpen
          phone={openedPhone}
          actions={actions}
          startsRenaming={opened.renaming}
          onOpenChange={(isOpen) => {
            if (!isOpen) close();
          }}
        />
      )}
      {opened?.kind === 'remove' && openedPhone && (
        <RemovePhoneDialog
          isOpen
          phone={openedPhone}
          onOpenChange={(isOpen) => {
            if (!isOpen) close();
          }}
        />
      )}
    </div>
  );
}
