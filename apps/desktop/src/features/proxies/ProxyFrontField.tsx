import { Plus } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useProxies } from '@/ipc/queries';
import { Select, SelectItem } from '@/ui/Select';
import { hasOwnFront, isUdpProtocol } from './proxyFront';
import { frontsOf } from './proxyRoute';
import type { ProxyDraft } from './useProxyDraft';
import { useProxyWhere } from './useProxyWhere';

const DIRECT = '__direct';
const ADD_PROXY = '__add-proxy';

export interface ProxyFrontFieldProps {
  draft: ProxyDraft;
  /** Offers 「新增代理伺服器…」 at the end of the list. */
  onAddProxy?: () => void;
}

/**
 * 「先經過」: the saved proxy that connections to this one go through first. The whole way is
 * written out only when more than one server comes before the proxy.
 */
export function ProxyFrontField({ draft, onAddProxy }: ProxyFrontFieldProps) {
  const { t } = useTranslation();
  const whereOf = useProxyWhere();
  const route = useRoute(draft);
  const error = draft.errors.front && describeError(draft.errors.front, currentLanguage());
  const { summary } = draft;

  let description = route;
  if (draft.isOverUdp) {
    description =
      summary && isUdpProtocol(summary.protocol)
        ? t('proxies.editor.frontUdpProtocol', {
            protocol: t(`proxies.protocols.${summary.protocol}`),
          })
        : t('proxies.editor.frontUdp');
  }

  return (
    <Select<string>
      label={t('proxies.editor.front')}
      description={description}
      errorMessage={error?.hint}
      isDisabled={draft.isOverUdp}
      value={draft.frontId ?? DIRECT}
      onChange={(key) => {
        if (key === ADD_PROXY) onAddProxy?.();
        else draft.setFront(key === DIRECT ? null : key);
      }}
    >
      <SelectItem id={DIRECT}>{t('proxies.editor.frontDirect')}</SelectItem>
      {draft.frontOptions.map((proxy) => (
        <SelectItem key={proxy.id} id={proxy.id} textValue={proxy.name} detail={whereOf(proxy)}>
          {proxy.name}
        </SelectItem>
      ))}
      {onAddProxy && (
        <SelectItem id={ADD_PROXY} icon={<Plus />} textValue={t('accountForm.addProxy')}>
          {t('accountForm.addProxy')}
        </SelectItem>
      )}
    </Select>
  );
}

/** "This computer → … → the proxy", when more than one server comes before the proxy. */
function useRoute({ existing, frontId, summary, values }: ProxyDraft): string | undefined {
  const { t } = useTranslation();
  const { data: proxies } = useProxies();
  const own = t('proxies.editor.frontOwn');
  const fronts = frontsOf({ id: existing?.id ?? '', frontId }, proxies ?? []);
  const steps = fronts
    .reverse()
    .flatMap((front) => (hasOwnFront(front.detail) ? [own, front.name] : [front.name]));
  if (hasOwnFront(summary?.detail)) steps.push(own);
  if (steps.length < 2) return undefined;
  const route = [...steps, values.name.trim() || t('proxies.editor.frontExit')].join(' → ');
  return t('proxies.editor.frontRoute', { route });
}
