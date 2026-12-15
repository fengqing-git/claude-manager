import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { useFormat } from '@/lib/useFormat';

/**
 * Seconds as a build counts them: 「0.4 秒」 for a quick step, 「14 秒」, 「1 分 12 秒」. Tenths only
 * when asked, so a running clock doesn't flicker.
 */
export function useBuildTime() {
  const { t } = useTranslation();
  const { locale } = useFormat();
  return useMemo(() => {
    const tenths = new Intl.NumberFormat(locale, {
      minimumFractionDigits: 1,
      maximumFractionDigits: 1,
    });
    const whole = new Intl.NumberFormat(locale, { maximumFractionDigits: 0 });
    return (milliseconds: number, precise = false) => {
      const seconds = Math.max(0, milliseconds) / 1000;
      if (precise && seconds < 10) {
        return t('developer.time.seconds', { seconds: tenths.format(seconds) });
      }
      if (seconds < 60) {
        return t('developer.time.seconds', { seconds: whole.format(Math.floor(seconds)) });
      }
      return t('developer.time.minutes', {
        minutes: whole.format(Math.floor(seconds / 60)),
        seconds: whole.format(Math.floor(seconds % 60)),
      });
    };
  }, [t, locale]);
}
