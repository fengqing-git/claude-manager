import { useProxyReports } from '@/ipc/queries';
import type { ProxyServer } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { useProtocolPrefix } from './ProxyProtocolTag';
import { proxyAddress } from './proxyLink';

/** What tells a proxy from the others in a menu: where its last test came out, else its address. */
export function useProxyWhere() {
  const format = useFormat();
  const reports = useProxyReports();
  const withProtocol = useProtocolPrefix();
  return (proxy: ProxyServer) => {
    const exit = reports[proxy.id];
    return withProtocol(
      proxy,
      exit?.exitIp && exit.country
        ? `${exit.exitIp} · ${format.country(exit.country)}`
        : proxyAddress(proxy.host, proxy.port),
    );
  };
}
