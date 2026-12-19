import '@/ui/tokens.css';
import '@/ui/motion.css';
import '@/ui/base.css';
import '@/i18n/types';
import { LucideProvider } from 'lucide-react';
import { I18nProvider } from 'react-aria-components';
import { createRoot } from 'react-dom/client';
import { I18nextProvider } from 'react-i18next';
import { WindowSessionBar } from '@/features/grants/WindowSessionBar';
import { LinkedBar } from '@/features/linkedWindow/LinkedBar';
import { ariaLocale, i18n } from '@/i18n';
import { renderErrorOptions } from '@/lib/renderErrors';
import { dressPage } from '../dressPage';
import type { MountSession } from './sessionSlot';

/** The bar's own chunk: React, the app's design tokens and the bar, once it has words. */
export const mountSession: MountSession = (strip, end) => {
  const root = createRoot(strip, renderErrorOptions({ toGuiLog: false }));
  return {
    show(message) {
      const { language, platform } = message;
      dressPage(language, platform);
      root.render(
        <I18nextProvider i18n={i18n}>
          <I18nProvider locale={ariaLocale(language)}>
            <LucideProvider strokeWidth={1.75} size={16}>
              {message.type === 'linked' ? (
                <LinkedBar label={message.label} />
              ) : (
                <WindowSessionBar
                  key={message.grant?.id}
                  grant={message.grant}
                  onEnd={end}
                  look="strip"
                  isTitleBar
                />
              )}
            </LucideProvider>
          </I18nProvider>
        </I18nextProvider>,
      );
    },
  };
};
