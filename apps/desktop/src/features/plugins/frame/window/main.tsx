import '@/ui/tokens.css';
import '@/ui/motion.css';
import '@/ui/base.css';
import '@/i18n/types';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { I18nextProvider } from 'react-i18next';
import { i18n } from '@/i18n';
import { markUnseenPage } from '@/lib/pageVisibility';
import { detectHost } from '@/lib/platform';
import { renderErrorOptions } from '@/lib/renderErrors';
import { FloatingWindow } from './FloatingWindow';
import type { PluginWindowSource } from './feed';
import { PluginWindow } from './PluginWindow';

// A plugin's page in a window of its own (plugin.html): the shell opened it for one plugin and
// one page, and keeps both.

const root = document.getElementById('root');
if (!root) throw new Error('plugin.html is missing #root');
const container = root;
markUnseenPage(document.documentElement);

async function windowSource(): Promise<PluginWindowSource | null> {
  if (detectHost() === 'tauri') {
    const { tauriWindowSource } = await import('./tauriSource');
    return tauriWindowSource();
  }
  if (!import.meta.env.DEV) return null;
  const { previewWindowSource } = await import('../preview');
  return previewWindowSource(new URLSearchParams(window.location.search));
}

void windowSource().then((source) => {
  if (!source) return;
  createRoot(container, renderErrorOptions({ toGuiLog: false })).render(
    <StrictMode>
      <I18nextProvider i18n={i18n}>
        {source.floating ? (
          <FloatingWindow source={source} controls={source.floating} />
        ) : (
          <PluginWindow source={source} />
        )}
      </I18nextProvider>
    </StrictMode>,
  );
});
