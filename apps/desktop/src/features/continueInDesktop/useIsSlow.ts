import { useEffect, useState } from 'react';
import { i18n } from '@/i18n';
import { announce } from '@/ui/LiveRegion';

const SLOW_MS = 6000;

/**
 * True once handing it over has taken so long that Claude Desktop may be asking something, which
 * is then said aloud too.
 */
export function useIsSlow(isHanding: boolean): boolean {
  const [isSlow, setSlow] = useState(false);
  useEffect(() => {
    if (!isHanding) return;
    const timer = window.setTimeout(() => {
      setSlow(true);
      announce(i18n.t('continueInDesktop.slow'));
    }, SLOW_MS);
    return () => {
      window.clearTimeout(timer);
      setSlow(false);
    };
  }, [isHanding]);
  return isSlow;
}
