import '@/ui/tokens.css';
import '@/ui/motion.css';
import './notice.css';
import '@/i18n/types';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { markUnseenPage } from '@/lib/pageVisibility';
import { detectHost } from '@/lib/platform';
import { renderErrorOptions } from '@/lib/renderErrors';
import { applyLook, NoticeApp } from './NoticeApp';
import type { NoticeLook, NoticeShell } from './shell/shell';
import { tauriShell } from './shell/tauriShell';

// The notice window (docs/desktop.md, 〈通知小窗〉): cards at the corner of the screen the main
// window is on. The shell names the app's language and appearance in the address, notice.html
// ?lang=zh-TW&theme=dark, so the first card is drawn in them.

const root = document.getElementById('notices');
if (!root) throw new Error('notice.html is missing #notices');

const params = new URLSearchParams(window.location.search);
const theme = params.get('theme');
const look: NoticeLook = {
  language: params.get('lang') ?? navigator.language,
  theme: theme === 'light' || theme === 'dark' ? theme : null,
};
applyLook(look);
markUnseenPage(document.documentElement);

const page = createRoot(root, renderErrorOptions({ toGuiLog: false }));
const show = (shell: NoticeShell) => {
  page.render(
    <StrictMode>
      <NoticeApp shell={shell} look={look} />
    </StrictMode>,
  );
};

if (import.meta.env.DEV && detectHost() === 'browser') {
  void import('./preview/previewShell').then(({ previewShell }) =>
    show(previewShell(params, look)),
  );
} else {
  show(tauriShell);
}
