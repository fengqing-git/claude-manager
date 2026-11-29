import { isLanguage } from '@/i18n';
import type { ProxyReport } from '@/ipc/proxyChecks';
import type { Instance, InstanceView, Language } from '@/ipc/types';
import { localeForRegion, timezoneForRegion } from './regionDefaults';

export function matchingLocationOverride(instance: Instance, report: ProxyReport | undefined) {
  const override = instance.proxyLocationOverride;
  return override && report?.exitIp && override.exitIp === report.exitIp ? override : null;
}

export function environmentForProxy(view: InstanceView, report: ProxyReport | undefined) {
  const override = matchingLocationOverride(view.instance, report);
  const country = override?.countryCode ?? report?.location?.countryCode ?? report?.country ?? null;
  return {
    timezone: timezoneForRegion(
      country,
      view.instance.environment.timezone,
      override?.timezone ?? report?.location?.timezone,
    ),
    locale: localeForRegion(country, view.instance.environment.locale),
  };
}

const CITY_NAMES: Record<string, Record<Language, string>> = {
  Chicago: { 'zh-TW': '芝加哥', 'zh-CN': '芝加哥', ja: 'シカゴ', en: 'Chicago' },
  'Los Angeles': { 'zh-TW': '洛杉磯', 'zh-CN': '洛杉矶', ja: 'ロサンゼルス', en: 'Los Angeles' },
  'New York': { 'zh-TW': '紐約', 'zh-CN': '纽约', ja: 'ニューヨーク', en: 'New York' },
  'San Francisco': {
    'zh-TW': '舊金山',
    'zh-CN': '旧金山',
    ja: 'サンフランシスコ',
    en: 'San Francisco',
  },
  Seattle: { 'zh-TW': '西雅圖', 'zh-CN': '西雅图', ja: 'シアトル', en: 'Seattle' },
  Taipei: { 'zh-TW': '台北', 'zh-CN': '台北', ja: '台北', en: 'Taipei' },
  Tokyo: { 'zh-TW': '東京', 'zh-CN': '东京', ja: '東京', en: 'Tokyo' },
  London: { 'zh-TW': '倫敦', 'zh-CN': '伦敦', ja: 'ロンドン', en: 'London' },
};

export function cityLabel(city: string, language: string) {
  return CITY_NAMES[city]?.[isLanguage(language) ? language : 'en'] ?? city;
}

export function localeParts(locale: string) {
  const [name = ''] = locale.split('.');
  const [language = '', country = ''] = name.split('_');
  return { language, country };
}
