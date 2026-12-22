import { useTranslation } from 'react-i18next';
import type { ProxyProtocol, ProxyServer } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import styles from './ProxyProtocolTag.module.css';
import { isLinkProxy } from './proxyLink';

export interface ProxyProtocolTagProps {
  protocol: ProxyProtocol;
  /** `regular` sits beside a field-sized summary; `small` beside a name in a list. */
  size?: 'small' | 'regular';
  className?: string;
}

/** The protocol a proxy speaks, as a quiet tag: 「VLESS」, 「Hysteria 2」. */
export function ProxyProtocolTag({ protocol, size = 'small', className }: ProxyProtocolTagProps) {
  const { t } = useTranslation();
  return (
    <span className={classNames(styles.tag, className)} data-size={size}>
      {t(`proxies.protocols.${protocol}`)}
    </span>
  );
}

/**
 * "VLESS · …" for a proxy that isn't SOCKS5, where a tag doesn't fit. SOCKS5 goes unsaid, but
 * not that it goes through a front node.
 */
export function useProtocolPrefix() {
  const { t } = useTranslation();
  return (proxy: Pick<ProxyServer, 'protocol' | 'detail'>, text: string) => {
    if (!isLinkProxy(proxy)) return text;
    const { protocol } = proxy;
    const way = protocol === 'socks5' ? t('proxies.chained') : t(`proxies.protocols.${protocol}`);
    return `${way} · ${text}`;
  };
}
