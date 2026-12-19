import '@xterm/xterm/css/xterm.css';
import './ui/tokens.css';
import './ui/motion.css';
import './ui/base.css';
import './features/wallpaper/wallpaper.css';
import './i18n/types';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { I18nextProvider } from 'react-i18next';
import { App } from './app/App';
import { LaunchBlockedScreen } from './features/launch/LaunchBlockedScreen';
import { i18n } from './i18n';
import { connect } from './ipc/connect';
import { markUnseenPage } from './lib/pageVisibility';
import { renderErrorOptions } from './lib/renderErrors';

const root = document.getElementById('root');
if (!root) throw new Error('index.html is missing #root');

const connection = connect();
const container = root;
markUnseenPage(document.documentElement);

async function start(): Promise<void> {
  // Opened outside the Applications folder, the shell started nothing; the window only offers to
  // move the app.
  const blocked = await connection.host.launchBlocked().catch(() => null);
  // Not knowing whether the window shows another computer, it shows nothing.
  const linked = blocked ? null : await connection.host.linkedWindow();
  createRoot(container, renderErrorOptions({ toGuiLog: true })).render(
    <StrictMode>
      {blocked ? (
        <I18nextProvider i18n={i18n}>
          <LaunchBlockedScreen host={connection.host} location={blocked} />
        </I18nextProvider>
      ) : (
        <App connection={connection} linked={linked} />
      )}
    </StrictMode>,
  );
  // Started with CM_SELF_TEST (outside the installed app), the app measures itself and quits.
  if (!blocked && '__CM_SELF_TEST__' in window) {
    const { runRequestedSelfTest } = await import('./features/dev/selfTest');
    await runRequestedSelfTest(connection);
  }
}

void start();
