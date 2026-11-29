import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { useProtocolPrefix } from '@/features/proxies/ProxyProtocolTag';
import { proxyAddress } from '@/features/proxies/proxyLink';
import { useProxies, useSshServers } from '@/ipc/queries';
import { Collapse } from '@/lib/motion/Collapse';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { Select, SelectItem } from '@/ui/Select';
import styles from './SshServerEditor.module.css';
import { sshAddress } from './sshServer';
import type { RouteChoice, SshServerDraft } from './useSshServerDraft';

/** Straight there, through another registered server, or through a proxy of any protocol. */
export function SshRouteFields({ draft }: { draft: SshServerDraft }) {
  const { t } = useTranslation();
  const labelId = useId();
  const { data: servers } = useSshServers();
  const { data: proxies } = useProxies();
  const withProtocol = useProtocolPrefix();
  const { values, errors, existing } = draft;
  // Any other server can carry this one; the daemon refuses a loop with its reason.
  const jumps = (servers ?? []).filter((server) => server.id !== existing?.id);
  const proxyList = proxies ?? [];

  return (
    <div className={styles.section}>
      <span id={labelId} className={styles.sectionLabel}>
        {t('sshServers.editor.route')}
      </span>
      <SegmentedControl<RouteChoice>
        aria-labelledby={labelId}
        className={styles.segmented}
        value={values.routeChoice}
        onChange={draft.setRouteChoice}
        segments={[
          { id: 'direct', label: t('sshServers.editor.routeDirect') },
          { id: 'jump', label: t('sshServers.editor.routeJump') },
          { id: 'proxy', label: t('sshServers.editor.routeProxy') },
        ]}
      />
      <Collapse isOpen={values.routeChoice === 'jump'} gap="10px">
        {jumps.length === 0 ? (
          <p className={styles.quiet}>{t('sshServers.editor.jumpNone')}</p>
        ) : (
          <Select<string>
            className={styles.routeTarget}
            label={t('sshServers.editor.jumpServer')}
            placeholder={t('sshServers.editor.choose')}
            value={values.jumpVia}
            onChange={draft.setJumpVia}
            errorMessage={errors.jump}
          >
            {jumps.map((server) => (
              <SelectItem
                key={server.id}
                id={server.id}
                textValue={server.name}
                detail={sshAddress(server)}
              >
                {server.name}
              </SelectItem>
            ))}
          </Select>
        )}
      </Collapse>
      <Collapse isOpen={values.routeChoice === 'proxy'} gap="10px">
        {proxyList.length === 0 ? (
          <p className={styles.quiet}>{t('sshServers.editor.proxyNone')}</p>
        ) : (
          <Select<string>
            className={styles.routeTarget}
            label={t('sshServers.editor.proxy')}
            placeholder={t('sshServers.editor.choose')}
            value={values.proxyId}
            onChange={draft.setProxyId}
            errorMessage={errors.proxy}
          >
            {proxyList.map((proxy) => (
              <SelectItem
                key={proxy.id}
                id={proxy.id}
                textValue={proxy.name}
                detail={withProtocol(proxy.protocol, proxyAddress(proxy.host, proxy.port))}
              >
                {proxy.name}
              </SelectItem>
            ))}
          </Select>
        )}
      </Collapse>
    </div>
  );
}
