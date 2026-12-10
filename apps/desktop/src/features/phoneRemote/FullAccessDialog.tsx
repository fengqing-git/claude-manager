import { ShieldAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { PairedPhone } from '@/ipc/types';
import { SwitchGrantDialog } from './SwitchGrantDialog';
import type { useRemoteActions } from './useRemoteActions';

export interface FullAccessDialogProps {
  phone: PairedPhone;
  actions: ReturnType<typeof useRemoteActions>;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}

/** 「要讓「…」使用完整訪問權限嗎？」, and what full access lets the phone do. */
export function FullAccessDialog({ phone, actions, isOpen, onOpenChange }: FullAccessDialogProps) {
  const { t } = useTranslation();
  return (
    <SwitchGrantDialog
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      icon={<ShieldAlert />}
      title={t('settings.phone.fullAccess.title', { name: phone.name })}
      confirmLabel={t('settings.phone.fullAccess.confirm')}
      grantedTitle={t('settings.phone.fullAccess.granted', { name: phone.name })}
      purpose="fullAccess"
      grant={() => actions.grantFullAccess(phone)}
    >
      <p>{t('settings.phone.fullAccess.body')}</p>
    </SwitchGrantDialog>
  );
}
