import { useTranslation } from 'react-i18next';
import type { ProxyProtocol } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import styles from './ProxyProtocolTag.module.css';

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

/** "VLESS · …" for a proxy that isn't SOCKS5, where a tag doesn't fit; SOCKS5 goes unsaid. */
export function useProtocolPrefix() {
  const { t } = useTranslation();
  return (protocol: ProxyProtocol, text: string) =>
    protocol === 'socks5' ? text : `${t(`proxies.protocols.${protocol}`)} · ${text}`;
}
