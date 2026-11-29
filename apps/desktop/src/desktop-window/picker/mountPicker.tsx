import '@/ui/tokens.css';
import '@/ui/motion.css';
import '@/ui/base.css';
import '@/i18n/types';
import { I18nProvider } from 'react-aria-components';
import { createRoot } from 'react-dom/client';
import { I18nextProvider } from 'react-i18next';
import { ariaLocale, i18n, languageTag } from '@/i18n';
import { hasClassicScrollbars } from '@/lib/scrollbars';
import type { PickerMessage } from '../protocol';
import { FolderPicker } from './FolderPicker';
import type { MountPicker } from './pickerSlot';

/** How long a leaving sheet may take before it is removed anyway (a hidden window's fade). */
const LEAVE_LIMIT_MS = 1000;

/**
 * The picker's own chunk: React, the app's design tokens and the picker, loaded on the window's
 * first folder request. One root holds at most one sheet.
 */
export const mountPicker: MountPicker = ({ host, onDone, onGone }) => {
  const container = document.createElement('div');
  container.className = 'desktop-picker';
  document.body.append(container);
  const root = createRoot(container);
  let shown: { message: PickerMessage; isOpen: boolean } | null = null;

  const render = () => {
    if (!shown) {
      root.render(null);
      return;
    }
    const { message, isOpen } = shown;
    const { request } = message;
    root.render(
      <I18nextProvider i18n={i18n}>
        <I18nProvider locale={ariaLocale(message.language)}>
          <FolderPicker
            key={request}
            message={message}
            host={host}
            isOpen={isOpen}
            onDone={() => onDone(request)}
            onGone={() => onGone(request)}
          />
        </I18nProvider>
      </I18nextProvider>,
    );
  };

  return {
    show(message) {
      void i18n.changeLanguage(message.language);
      const root = document.documentElement;
      root.lang = languageTag(message.language);
      root.dataset.platform = message.platform === 'windows' ? 'windows' : 'mac';
      // Thin rounded scrollbars where the system draws classic ones, as in the app.
      root.dataset.scrollbars = hasClassicScrollbars() ? 'classic' : 'overlay';
      shown = { message, isOpen: true };
      render();
    },
    hide(request) {
      if (shown?.message.request !== request || !shown.isOpen) return;
      shown = { ...shown, isOpen: false };
      render();
      window.setTimeout(() => {
        if (shown?.message.request !== request || shown.isOpen) return;
        shown = null;
        render();
      }, LEAVE_LIMIT_MS);
    },
  };
};
