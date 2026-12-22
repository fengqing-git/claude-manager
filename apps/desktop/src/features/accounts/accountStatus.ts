import type { TFunction } from 'i18next';
import type {
  ApiError,
  InstanceState,
  InstanceStatus,
  InstanceView,
  Language,
  Progress,
  ProxyServer,
  SetupState,
} from '@/ipc/types';
import type { StatusTone } from '@/ui/StatusDot';
import { describeAccountError } from './hiddenProxy';
import { awaitsTimezone } from './proxyRegion';

export function stateTone(state: InstanceState): StatusTone {
  switch (state.kind) {
    case 'running':
      return 'ok';
    case 'starting':
    case 'stopping':
    case 'deleting':
      return 'warn';
    case 'failed':
      return 'danger';
    case 'stopped':
      return 'off';
  }
}

export function stateLabel(state: InstanceState, t: TFunction): string {
  return t(`status.${state.kind}`);
}

/**
 * Why a running account has no network: its proxy can't be used (for example its new
 * settings couldn't be read), so the daemon cut the account off rather than let it go
 * around the proxy. Null while the network works.
 */
export function networkCutBy(status: InstanceStatus): ApiError | null {
  return status.state.kind === 'running' ? status.lastError : null;
}

/** Whether the account is up or on its way up, so Stop is the useful action. */
export function isActive(state: InstanceState): boolean {
  return state.kind === 'starting' || state.kind === 'running' || state.kind === 'stopping';
}

/** Whether `claude` sessions still wait for Claude Code's first-time install. */
export function isSettingUp(setup: SetupState | undefined): boolean {
  return setup !== undefined && setup.kind !== 'done';
}

export function commandOf(view: InstanceView): string {
  return `claude${view.instance.slot}`;
}

/**
 * A version that doesn't exist won't install on a retry; a failed switch leaves the version
 * installed before; other failures will be retried.
 */
function setupFailure(t: TFunction, error: ApiError): string {
  const version = error.params?.version ?? '';
  switch (error.code) {
    case 'claude_version_unavailable':
      return t('status.claudeVersionUnavailable', { version });
    case 'claude_version_switch_failed':
      return t('status.claudeVersionSwitchFailed', { version });
    default:
      return t('status.setupFailed');
  }
}

export interface StatusContext {
  t: TFunction;
  language: Language;
  proxy: ProxyServer | undefined;
  progress: Progress | undefined;
  now: number;
  duration: (milliseconds: number) => string;
  relative: (timestamp: string) => string;
}

/** A start that waits for the proxy, and why when that is for the account's time zone. */
export function checkingProxyText(
  { instance }: InstanceView,
  { t, proxy }: Pick<StatusContext, 't' | 'proxy'>,
): string {
  if (awaitsTimezone(instance)) {
    return proxy
      ? t('phaseDetail.locatingProxy', { proxy: proxy.name })
      : t('phaseDetail.locatingProxyUnnamed');
  }
  return proxy
    ? t('phaseDetail.checkingProxy', { proxy: proxy.name })
    : t('phaseDetail.checkingProxyUnnamed');
}

/** What the account is doing right now, after the state label: phase, sessions, uptime. */
export function statusDetail(view: InstanceView, context: StatusContext): string[] {
  const { t } = context;
  const { state, since, sessions, setup } = view.status;
  switch (state.kind) {
    case 'running': {
      // "0 sessions" says nothing; an account without any just leaves the count out.
      const count = sessions > 0 ? [t('status.sessions', { count: sessions })] : [];
      if (networkCutBy(view.status)) return [t('status.networkPaused'), ...count];
      if (setup?.kind === 'failed') return [setupFailure(t, setup.error), ...count];
      if (isSettingUp(setup)) return [t('status.settingUp'), ...count];
      return [
        ...count,
        t('status.uptime', { duration: context.duration(context.now - Date.parse(since)) }),
      ];
    }
    case 'starting': {
      const { phase } = state;
      if (phase === 'checkingProxy') return [checkingProxyText(view, context)];
      const percent = context.progress?.phase === phase ? context.progress.percent : null;
      if (phase === 'firstTimeSetup' && percent !== null) {
        return [t('phaseDetail.firstTimeSetupPercent', { percent })];
      }
      return [t(`phaseDetail.${phase}`)];
    }
    case 'failed':
      return [describeAccountError(state.error, view, context.language).title];
    case 'stopped':
      return [context.relative(since)];
    case 'stopping':
    case 'deleting':
      return [];
  }
}

/**
 * "Work，claude1，執行中，2 個工作階段": the name a screen reader reads for an account. An
 * account that can't start says why (`cantStart`): "Research，claude4，已停止，公司不允許在這裡使用".
 */
export function accessibleName(view: InstanceView, t: TFunction, cantStart?: string): string {
  const { state, sessions } = view.status;
  const base = t('account.accessibleName', {
    name: view.instance.name,
    command: commandOf(view),
    status: stateLabel(state, t),
  });
  const separator = t('common.listSeparator');
  if (cantStart) return `${base}${separator}${cantStart}`;
  if (state.kind !== 'running') return base;
  const network = networkCutBy(view.status) ? `${separator}${t('status.networkPaused')}` : '';
  const count = sessions > 0 ? `${separator}${t('status.sessions', { count: sessions })}` : '';
  return `${base}${network}${count}`;
}
