import { Ellipsis, Pencil, RefreshCw, Trash } from 'lucide-react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { isFailing, liveHealthOf } from '@/ipc/proxyChecks';
import { useIsCheckingProxy, useProxyReport } from '@/ipc/queries';
import type { ApiError, InstanceView, ProxyId, ProxyServer } from '@/ipc/types';
import { joinedCjk } from '@/lib/format';
import { Collapse } from '@/lib/motion/Collapse';
import type { ListMotionRowProps } from '@/lib/motion/useListMotion';
import { Button } from '@/ui/Button';
import { ContextMenu, useContextMenu } from '@/ui/ContextMenu';
import { IconButton } from '@/ui/IconButton';
import { InlineError } from '@/ui/InlineError';
import { ListRow, ListRowButton } from '@/ui/List';
import { Menu, MenuItem } from '@/ui/Menu';
import { StatusDot } from '@/ui/StatusDot';
import { ProxyProtocolTag } from './ProxyProtocolTag';
import styles from './ProxyRow.module.css';
import { HEALTH_TONES, ProxyStatus, proxyStateOf } from './ProxyStatus';
import { ProxyUsers } from './ProxyUsers';
import { proxyAddress } from './proxyLink';
import { directlyBehind, frontsOf } from './proxyRoute';
import { proxyToFix } from './proxyToFix';
import { useProxyDetail } from './useProxyDetail';

export interface ProxyRowProps {
  proxy: ProxyServer;
  /** Every proxy, to tell which ones this one goes through and which go through it. */
  proxies: readonly ProxyServer[];
  /** The accounts set to use this proxy. */
  users: InstanceView[];
  onTest: (proxy: ProxyServer) => void;
  onDelete: (proxy: ProxyServer) => void;
  /** From the list's `useListMotion`. */
  motion?: ListMotionRowProps;
}

/** One proxy: how it is doing, where it leads, and who uses it. The row opens its editor. */
export function ProxyRow({ proxy, proxies, users, onTest, onDelete, motion }: ProxyRowProps) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const detail = useProxyDetail(proxy.detail);
  const [front] = frontsOf(proxy, proxies);
  const report = useProxyReport(proxy.id);
  const isChecking = useIsCheckingProxy(proxy.id);
  const { triggerProps, state: menuState } = useContextMenu();
  const live = liveHealthOf(proxy.id, users);
  const state = proxyStateOf(report, live);
  const openEditor = (id: ProxyId) => dialogs.open({ kind: 'proxyEditor', proxyId: id });
  const edit = () => openEditor(proxy.id);
  const menuLabel = t('proxies.more', { name: proxy.name });
  const status = isChecking
    ? t('proxyHealth.checking')
    : state === 'unknown'
      ? t('proxies.untested')
      : t(`proxyHealth.${state}`);

  const items = (
    <>
      <MenuItem id="edit" icon={<Pencil />} onAction={edit}>
        {t('proxies.edit')}
      </MenuItem>
      <MenuItem id="delete" icon={<Trash />} isDestructive onAction={() => onDelete(proxy)}>
        {t('proxies.delete')}
      </MenuItem>
    </>
  );

  // The test's own reason when it found the failure; otherwise the accounts' connections did.
  let problem: ApiError | null = null;
  if (isFailing(state) && !isChecking) {
    problem =
      report?.state === state && report.error
        ? report.error
        : {
            code: state === 'authFailed' ? 'proxy_auth_failed' : 'proxy_unreachable',
            message: '',
            params: { proxy: proxy.name },
          };
  }
  const problemText = problem && describeError(problem, currentLanguage());
  const toFix = (problem && proxyToFix(problem, proxies)) ?? proxy;

  return (
    <ListRow className={styles.row} data-state={state} {...triggerProps} {...motion}>
      <div className={styles.identity}>
        <StatusDot tone={HEALTH_TONES[state]} className={styles.dot} />
        <p className={styles.title}>
          <ListRowButton
            onPress={edit}
            aria-label={t('proxies.rowLabel', { name: proxy.name, status })}
            className={styles.name}
          >
            {proxy.name}
          </ListRowButton>
          <ProxyProtocolTag protocol={proxy.protocol} />
        </p>
        <p className={styles.address} data-through={front ? true : undefined}>
          <span className={styles.addressText}>{proxyAddress(proxy.host, proxy.port)}</span>
          {front && (
            <>
              <span className={styles.separator} aria-hidden="true">
                ·
              </span>
              <span className={styles.through}>
                {joinedCjk(t('proxies.editor.through', { name: front.name }))}
              </span>
            </>
          )}
          {detail && (
            <>
              <span className={styles.separator} aria-hidden="true">
                ·
              </span>
              <span className={styles.detail} title={detail}>
                {detail}
              </span>
            </>
          )}
        </p>
      </div>
      <ProxyStatus className={styles.exit} report={report} live={live} isChecking={isChecking} />
      <ProxyUsers
        className={styles.users}
        proxyName={proxy.name}
        users={users}
        passers={directlyBehind(proxy.id, proxies)}
      />
      <div className={styles.actions}>
        <Button
          size="small"
          icon={<RefreshCw />}
          className={styles.test}
          aria-label={t('proxies.testName', { name: proxy.name })}
          isPending={isChecking}
          onPress={() => onTest(proxy)}
        >
          {t('proxies.test')}
        </Button>
        <MenuTrigger>
          <IconButton label={menuLabel} icon={<Ellipsis />} />
          <Menu aria-label={menuLabel}>{items}</Menu>
        </MenuTrigger>
      </div>
      <Collapse isOpen={Boolean(problem && problemText)} className={styles.notice}>
        {problemText && (
          <InlineError
            title={problemText.title}
            hint={problemText.hint}
            actions={
              <Button size="small" variant="primary" onPress={() => openEditor(toFix.id)}>
                {toFix.id === proxy.id
                  ? t('proxies.edit')
                  : t('proxies.editor.frontEdit', { name: toFix.name })}
              </Button>
            }
          />
        )}
      </Collapse>
      <ContextMenu state={menuState} aria-label={proxy.name}>
        {items}
      </ContextMenu>
    </ListRow>
  );
}
