import { Ellipsis } from 'lucide-react';
import { useState } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { ClaudeEngine, ClaudeEngines, InstanceView } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem } from '@/ui/Menu';
import { engineWho } from './engineText';

/** Signing in again, and out, for an engine that works. */
export function EngineMore({
  view,
  engines,
  engine,
  onAgain,
}: {
  view: InstanceView;
  engines: ClaudeEngines;
  engine: ClaudeEngine;
  onAgain: () => void;
}) {
  const { t } = useTranslation();
  const client = useDaemon();
  const showError = useErrorToast();
  const [asks, setAsks] = useState(false);
  const isCli = engine === 'cli';
  // Signing out goes through Claude Code in Linux.
  const isRunning = view.status.state.kind === 'running';
  const email = engineWho(t, engines[engine]) ?? '';
  const label = tightenPunctuation(
    t('engine.action.more', { engine: spacedName(t(`engine.name.${engine}`)) }),
  );
  const signOut = () =>
    client
      .call('engine.signOut', { instance: view.instance.id, engine })
      .catch((error: unknown) => showError(error, { instanceId: view.instance.id }));
  const leave = t(isCli ? 'engine.action.signOutCli' : 'engine.action.revoke');
  return (
    <>
      <MenuTrigger>
        <IconButton size="small" label={label} icon={<Ellipsis />} />
        <Menu
          aria-label={label}
          onAction={(key) => {
            if (key === 'again') onAgain();
            else setAsks(true);
          }}
        >
          {isCli && <MenuItem id="again">{t('engine.auth.againCli')}</MenuItem>}
          <MenuItem
            id="leave"
            isDestructive
            isDisabled={!isRunning}
            detail={isRunning ? undefined : t('engine.revoke.needsRunning')}
          >
            {leave}
          </MenuItem>
        </Menu>
      </MenuTrigger>
      <AlertDialog
        isOpen={asks}
        onOpenChange={setAsks}
        title={t(isCli ? 'engine.revoke.titleCli' : 'engine.revoke.titleDesktop', { email })}
        actions={(close) => (
          <>
            <Button autoFocus onPress={close}>
              {t('engine.action.cancel')}
            </Button>
            <Button
              variant="destructive"
              onPress={() => {
                close();
                void signOut();
              }}
            >
              {leave}
            </Button>
          </>
        )}
      >
        {t(isCli ? 'engine.revoke.bodyCli' : 'engine.revoke.bodyDesktop')}
      </AlertDialog>
    </>
  );
}
