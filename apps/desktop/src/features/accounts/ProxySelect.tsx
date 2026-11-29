import { Plus } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useProtocolPrefix } from '@/features/proxies/ProxyProtocolTag';
import { proxyAddress } from '@/features/proxies/proxyLink';
import { useInstances, useProxies, useProxyReports } from '@/ipc/queries';
import type { ProxyId } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Select, SelectItem } from '@/ui/Select';

const ADD_PROXY = '__add-proxy';

export interface ProxySelectProps {
  value: ProxyId | null;
  onChange: (proxyId: ProxyId) => void;
  /** Offers 「新增代理伺服器…」 at the end of the list. */
  onAddProxy?: () => void;
  /** The account being edited, so its own use of a proxy isn't listed as sharing. */
  instanceId?: string;
  /** Null hides the label, for a settings row that already names the field. */
  label?: string | null;
  description?: string;
  errorMessage?: string;
  className?: string;
}

/** Picks a proxy, showing where each one exits so the choice is informed. */
export function ProxySelect({
  value,
  onChange,
  onAddProxy,
  instanceId,
  label,
  description,
  errorMessage,
  className,
}: ProxySelectProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const { data: proxies } = useProxies();
  const reports = useProxyReports();
  const { data: instances } = useInstances();
  const withProtocol = useProtocolPrefix();
  return (
    <Select<string>
      label={label === null ? undefined : (label ?? t('accountForm.proxy'))}
      aria-label={label === null ? t('accountForm.proxy') : undefined}
      description={description}
      errorMessage={errorMessage}
      className={className}
      value={value}
      placeholder={t('accountForm.noProxies')}
      onChange={(key) => {
        if (key === ADD_PROXY) onAddProxy?.();
        else onChange(key);
      }}
    >
      {(proxies ?? []).map((proxy) => {
        const exit = reports[proxy.id];
        const users = (instances ?? [])
          .filter((view) => view.instance.proxyId === proxy.id && view.instance.id !== instanceId)
          .map((view) => view.instance.name);
        const where = withProtocol(
          proxy.protocol,
          exit?.exitIp && exit.country
            ? `${exit.exitIp} · ${format.country(exit.country)}`
            : proxyAddress(proxy.host, proxy.port),
        );
        return (
          <SelectItem
            key={proxy.id}
            id={proxy.id}
            textValue={proxy.name}
            detail={
              users.length > 0
                ? `${where} · ${t('accountForm.proxyUsedBy', { accounts: format.list(users) })}`
                : where
            }
          >
            {proxy.name}
          </SelectItem>
        );
      })}
      {onAddProxy && (
        <SelectItem id={ADD_PROXY} icon={<Plus />} textValue={t('accountForm.addProxy')}>
          {t('accountForm.addProxy')}
        </SelectItem>
      )}
    </Select>
  );
}
