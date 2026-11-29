import { useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { getUiPreferences, setUiPreferences } from '@/app/uiPreferences';
import { toApiError } from '@/ipc/errors';
import { useInstanceMutation } from '@/ipc/mutations';
import { isFailing } from '@/ipc/proxyChecks';
import { useInstances, usePreferences, useProxies, useProxyReports } from '@/ipc/queries';
import { type ApiError, COLORS, type Color, type InstanceView, type ProxyId } from '@/ipc/types';
import { claudeVersionProblem } from '@/lib/claudeVersion';
import { instanceNameProblem } from '@/lib/validation';
import type { ClaudeVersionChoice } from './claudeVersion/ClaudeVersionRows';
import {
  claudeVersionProblemText,
  claudeVersionServerProblem,
} from './claudeVersion/claudeVersionText';
import { localeForRegion, systemTimezone, timezoneForRegion } from './regionDefaults';

export interface AccountDraft {
  name: string;
  color: Color | null;
  proxyId: ProxyId | null;
  followRegion: boolean;
  timezone: string;
  locale: string;
  cpus: number | null;
  memoryMib: number | null;
  diskGib: number | null;
  claudeVersionChoice: ClaudeVersionChoice;
  /** The version to hold Claude Code to, as typed; used only with `claudeVersionChoice: 'pinned'`. */
  claudeVersion: string;
}

/** Field errors the form shows in place; anything else is a general problem. */
export interface DraftErrors {
  name?: string;
  proxy?: string;
  timezone?: string;
  locale?: string;
  resources?: string;
  claudeVersion?: string;
  general?: ApiError;
}

const DEFAULT_LOCALE = 'en_US.UTF-8';

/**
 * State, validation, and submission for a new account, shared by the 「新增帳號」 sheet
 * and the first-run flow.
 */
export function useAccountDraft(onCreated?: (view: InstanceView) => void) {
  const { t } = useTranslation();
  const { data: instances } = useInstances();
  const { data: proxies } = useProxies();
  const reports = useProxyReports();
  const { data: preferences } = usePreferences();
  // Following the proxy's region needs a test of it to find out where it exits.
  const [draft, setDraft] = useState<AccountDraft>(() => ({
    name: '',
    color: null,
    proxyId: null,
    followRegion: true,
    timezone: systemTimezone(),
    locale: DEFAULT_LOCALE,
    cpus: null,
    memoryMib: null,
    diskGib: null,
    claudeVersionChoice: 'latest',
    claudeVersion: '',
  }));
  const [touched, setTouched] = useState(false);
  const [versionTouched, setVersionTouched] = useState(false);
  const [serverError, setServerError] = useState<ApiError | null>(null);

  const usedColors = new Set(instances?.map((view) => view.instance.color));
  const suggestedColor =
    COLORS.find((color) => !usedColors.has(color)) ??
    COLORS[(instances?.length ?? 0) % COLORS.length] ??
    'blue';
  // A working proxy no other account uses is the likely choice, then any working one.
  const usedProxies = new Set(instances?.map((view) => view.instance.proxyId));
  const working = [...(proxies ?? [])]
    .filter((proxy) => !isFailing(reports[proxy.id]?.state))
    .sort((a, b) => b.createdAt.localeCompare(a.createdAt));
  const suggestedProxy =
    working.find((proxy) => !usedProxies.has(proxy.id))?.id ?? working[0]?.id ?? null;

  const color = draft.color ?? suggestedColor;
  const proxyId = draft.proxyId ?? suggestedProxy;
  const region = proxyId ? (reports[proxyId]?.country ?? null) : null;
  const timezone = draft.followRegion ? timezoneForRegion(region, draft.timezone) : draft.timezone;
  const locale = draft.followRegion ? localeForRegion(region, draft.locale) : draft.locale;
  const resources = {
    cpus: draft.cpus ?? preferences?.defaultResources.cpus ?? 4,
    memoryMib: draft.memoryMib ?? preferences?.defaultResources.memoryMib ?? 4096,
    diskGib: draft.diskGib ?? preferences?.defaultResources.diskGib ?? 32,
  };

  const errors = useMemo<DraftErrors>(() => {
    const result: DraftErrors = {};
    const problem = instanceNameProblem(draft.name);
    const trimmed = draft.name.trim();
    if (touched && problem) result.name = t(`accountForm.nameErrors.${problem}`);
    else if (
      trimmed &&
      instances?.some((view) => view.instance.name.toLowerCase() === trimmed.toLowerCase())
    ) {
      result.name = t('accountForm.nameErrors.taken', { name: trimmed });
    }
    if (serverError) {
      const params = serverError.params ?? {};
      switch (serverError.code) {
        case 'invalid_name':
          result.name ??= t(`accountForm.nameErrors.${(params.problem ?? 'empty') as 'empty'}`);
          break;
        case 'name_taken':
          result.name ??= t('accountForm.nameErrors.taken', { name: params.name ?? trimmed });
          break;
        default: {
          const versionProblem = claudeVersionServerProblem(serverError);
          if (versionProblem) result.claudeVersion = claudeVersionProblemText(t, versionProblem);
          else result.general = serverError;
        }
      }
    }
    if (draft.claudeVersionChoice === 'pinned' && versionTouched && !result.claudeVersion) {
      const problem = claudeVersionProblem(draft.claudeVersion);
      if (problem) result.claudeVersion = claudeVersionProblemText(t, problem);
    }
    return result;
  }, [
    draft.name,
    draft.claudeVersionChoice,
    draft.claudeVersion,
    touched,
    versionTouched,
    instances,
    serverError,
    t,
  ]);

  const create = useInstanceMutation('instance.create', {
    onSuccess(view) {
      setUiPreferences({
        followProxyRegion: {
          ...getUiPreferences().followProxyRegion,
          [view.instance.id]: draft.followRegion,
        },
      });
      onCreated?.(view);
    },
    onError(error) {
      setServerError(toApiError(error));
    },
  });

  const update = (patch: Partial<AccountDraft>) => {
    setDraft((current) => ({ ...current, ...patch }));
    setServerError(null);
  };

  const isPinned = draft.claudeVersionChoice === 'pinned';
  const submit = () => {
    setTouched(true);
    if (isPinned) setVersionTouched(true);
    if (instanceNameProblem(draft.name) || errors.name) return;
    if (isPinned && (claudeVersionProblem(draft.claudeVersion) || errors.claudeVersion)) return;
    create.mutate({
      name: draft.name.trim(),
      color,
      proxyId,
      // Following an unknown region leaves the daemon's defaults (the Mac's own).
      timezone: draft.followRegion && !region ? null : timezone,
      locale: draft.followRegion && !region ? null : locale,
      resources,
      // Left out, the account follows the latest release.
      ...(isPinned ? { claudeVersion: draft.claudeVersion.trim() } : {}),
    });
  };

  return {
    draft: { ...draft, color, proxyId, timezone, locale, ...resources },
    regionKnown: region !== null,
    update,
    errors,
    submit,
    isSubmitting: create.isPending,
    // A version left empty is asked for on submit, where 「進階」 may be closed over it.
    canSubmit:
      draft.name.trim().length > 0 && !errors.name && !errors.claudeVersion && !create.isPending,
    markTouched: () => setTouched(true),
    /** Shows the version's problems once the field was left with something in it. */
    markVersionTouched: () => setVersionTouched(true),
  };
}

export type AccountDraftState = ReturnType<typeof useAccountDraft>;
