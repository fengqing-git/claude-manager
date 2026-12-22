import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import { type DesktopAppBridge, desktopAppFor } from '@/ipc/desktopApp';
import { useInstances } from '@/ipc/queries';
import type { Instance, InstanceId } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { showToast } from '@/ui/Toast';
import { timezoneCity } from './cityNames';
import { localeLabel } from './LocaleField';
import { followsProxy } from './proxyRegion';

/** A proxy that keeps coming out somewhere else is worth one notice, not one each time. */
export const TIMEZONE_NOTICE_EVERY_MS = 10 * 60_000;

async function isChromeOpen(bridge: DesktopAppBridge, id: InstanceId): Promise<boolean> {
  const statuses = await bridge.statuses();
  return statuses.some(
    ({ instance, app, phase }) =>
      instance === id && app === 'chrome' && (phase === 'opening' || phase === 'running'),
  );
}

/**
 * The background service keeps the time zone and language of an account that follows its proxy
 * in step with where the proxy comes out. What is open in the account may not: Claude reads
 * its time zone, and Google Chrome its language, only as they start. Whoever has them open is
 * told.
 */
export function useProxyRegionNotices(): void {
  const { t, i18n } = useTranslation();
  const format = useFormat();
  const host = useHost();
  const { data: instances } = useInstances();
  const environments = useRef(new Map<InstanceId, Instance['environment']>());
  const toldAt = useRef(new Map<InstanceId, number>());
  const words = useRef({ t, language: i18n.language, tag: format.locale });
  words.current = { t, language: i18n.language, tag: format.locale };

  useEffect(() => {
    for (const { instance, status } of instances ?? []) {
      const { id, name, environment } = instance;
      const before = environments.current.get(id);
      environments.current.set(id, environment);
      if (!before || !followsProxy(instance)) continue;
      if (environment.timezone !== before.timezone && status.sessions > 0) {
        const now = Date.now();
        const last = toldAt.current.get(id);
        if (last === undefined || now - last >= TIMEZONE_NOTICE_EVERY_MS) {
          toldAt.current.set(id, now);
          const { t: say, language } = words.current;
          showToast({
            title: say('accountSettings.timezoneFollowed.title', {
              name,
              city: timezoneCity(environment.timezone, language),
            }),
            description: say('accountSettings.timezoneFollowed.description'),
          });
        }
      }
      if (environment.locale === before.locale) continue;
      isChromeOpen(desktopAppFor(host), id)
        .then((isOpen) => {
          if (!isOpen) return;
          const { t: say, tag } = words.current;
          showToast({
            title: say('accountSettings.languageFollowed.title', {
              name,
              locale: localeLabel(environment.locale, tag),
            }),
            description: say('accountSettings.languageFollowed.description', { name }),
          });
        })
        .catch(() => {});
    }
  }, [host, instances]);
}
