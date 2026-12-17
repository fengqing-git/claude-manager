import { Outlet, useRouter } from '@tanstack/react-router';
import { LucideProvider } from 'lucide-react';
import { I18nProvider, RouterProvider } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { LinkedStrip } from '@/features/linkedWindow/LinkedStrip';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import { ariaLocale, currentLanguage } from '@/i18n';
import { isWindows } from '@/lib/platform';
import { LiveRegion } from '@/ui/LiveRegion';
import { ToastRegion } from '@/ui/Toast';
import { useBackspaceGuard } from './backspaceGuard';
import { useContextMenuGuard } from './contextMenuGuard';
import { DialogsProvider } from './DialogsProvider';
import { useAppearance } from './useAppearance';
import { useRevealWindow } from './useRevealWindow';
import { WindowControls } from './WindowControls';

/** Providers that need the router, plus everything that floats above every page. */
export function RootLayout() {
  const router = useRouter();
  // Subscribes to language changes, which the locale below follows.
  useTranslation();
  useAppearance();
  useRevealWindow();
  useContextMenuGuard();
  useBackspaceGuard();
  const linked = useLinkedWindow();
  const controls = isWindows() && <WindowControls />;
  return (
    <RouterProvider
      navigate={(path) => router.history.push(path)}
      useHref={(path) => router.history.createHref(path)}
    >
      <I18nProvider locale={ariaLocale(currentLanguage())}>
        <LucideProvider strokeWidth={1.75} size={16}>
          <DialogsProvider>
            {linked && <LinkedStrip linked={linked}>{controls}</LinkedStrip>}
            <Outlet />
            <ToastRegion />
            <LiveRegion />
            {!linked && controls}
          </DialogsProvider>
        </LucideProvider>
      </I18nProvider>
    </RouterProvider>
  );
}
