import { useQueryClient } from '@tanstack/react-query';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { SHORTCUTS } from '@/app/shortcuts';
import { forgetFolderPrefs } from '@/features/claudeChat/prefs/folderPrefs';
import { canSimulateRelaunch, simulateRelaunch } from '@/features/terminal/devRelaunch';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { mockScenarios } from '@/ipc/mock';
import { MOCK_EMAIL_CODE } from '@/ipc/mock/auth/mockAuth';
import type { MockChatSwitchState } from '@/ipc/mock/chatSwitches';
import type { MockScenarios as Scenarios } from '@/ipc/mock/scenarios';
import type { MockUpdateScenario } from '@/ipc/mock/updates';
import { queryKeys } from '@/ipc/queryKeys';
import { isWindows, shortcutLabel } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { CopyButton } from '@/ui/CopyButton';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';
import { PhoneRemoteScenarios } from './PhoneRemoteScenarios';

/** A lasting mock switch: on while the mock is in the state it names. */
interface SwitchItem {
  label: string;
  isOn: (state: MockChatSwitchState) => boolean;
  set: (isOn: boolean) => void;
}

function SwitchRow({
  item,
  state,
  onChanged,
}: {
  item: SwitchItem;
  state: MockChatSwitchState;
  onChanged: () => void;
}) {
  const labelId = useId();
  return (
    <SettingsRow label={item.label} labelId={labelId}>
      <Switch
        aria-labelledby={labelId}
        isSelected={item.isOn(state)}
        onChange={(isOn) => {
          item.set(isOn);
          onChanged();
        }}
      />
    </SettingsRow>
  );
}

/** The chat view's second batch: two words to type, one-off failures, drops and lasting switches. */
function ChatBatchTwo({ scenarios }: { scenarios: Scenarios }) {
  const { t } = useTranslation();
  const [state, setState] = useState(() => scenarios.chatSwitches());
  const words = [
    t(isWindows() ? 'dev.windows.chatFindWord' : 'dev.chatFindWord'),
    t('dev.chatBackgroundWord'),
    t('dev.chatSubSessionWord'),
  ];
  const actions = [
    { label: t('dev.chatFilesFail'), run: () => scenarios.failNextFileList() },
    { label: t('dev.chatFilesPartial'), run: () => scenarios.partialNextFileList() },
    { label: t('dev.chatFillBlocked'), run: () => scenarios.blockNextFill() },
    { label: t('dev.chatDropShared'), run: () => scenarios.dropFiles('shared') },
    { label: t('dev.chatDropOutside'), run: () => scenarios.dropFiles('outside') },
    { label: t('dev.chatDropImage'), run: () => scenarios.dropFiles('image') },
  ];
  const switches: SwitchItem[] = [
    {
      label: t('dev.chatFastRefused'),
      isOn: (now) => now.fastMode === 'refused',
      set: (isOn) => scenarios.fastMode(isOn ? 'refused' : 'ok'),
    },
    {
      label: t('dev.chatFastSilent'),
      isOn: (now) => now.fastMode === 'silent',
      set: (isOn) => scenarios.fastMode(isOn ? 'silent' : 'ok'),
    },
    {
      label: t('dev.chatStyleLocked'),
      isOn: (now) => now.outputStyles === 'locked',
      set: (isOn) => scenarios.outputStyles(isOn ? 'locked' : 'ok'),
    },
    {
      label: t('dev.chatStylePartial'),
      isOn: (now) => now.outputStyles === 'partial',
      set: (isOn) => scenarios.outputStyles(isOn ? 'partial' : 'ok'),
    },
    {
      label: t('dev.chatBilledByUsage'),
      isOn: (now) => now.isBilledByUsage,
      set: (isOn) => scenarios.billedByUsage(isOn),
    },
  ];
  return (
    <SettingsGroup title={t('dev.chatBatch2')}>
      {words.map((label) => (
        <SettingsRow key={label} label={label} />
      ))}
      {actions.map((item) => (
        <SettingsRow key={item.label} label={item.label}>
          <Button size="small" onPress={item.run}>
            {t('dev.run')}
          </Button>
        </SettingsRow>
      ))}
      {switches.map((item) => (
        <SwitchRow
          key={item.label}
          item={item}
          state={state}
          onChanged={() => setState(scenarios.chatSwitches())}
        />
      ))}
    </SettingsGroup>
  );
}

/** Development only: pushes the mock background service into hard-to-reach states. */
export function MockScenarios() {
  const { t } = useTranslation();
  const client = useDaemon();
  const host = useHost();
  const queryClient = useQueryClient();
  const scenarios = mockScenarios();
  if (!scenarios) return null;
  // The app asks where it runs from once per launch; these act as if it was launched from there.
  const relocate = (scenario: MockUpdateScenario) => {
    scenarios.appUpdate(scenario);
    void queryClient.invalidateQueries({ queryKey: queryKeys.appLocation });
  };
  const membership = [
    { label: t('dev.authSignedOut'), run: () => scenarios.auth('signedOut') },
    { label: t('dev.authSignedOutOffline'), run: () => scenarios.auth('signedOutOffline') },
    { label: t('dev.authSignedIn'), run: () => scenarios.auth('signedIn') },
    { label: t('dev.authSignedInOffline'), run: () => scenarios.auth('offline') },
    { label: t('dev.authOnline'), run: () => scenarios.auth('online') },
    { label: t('dev.authAvatar'), run: () => scenarios.auth('avatar') },
    { label: t('dev.authAnnouncements'), run: () => scenarios.auth('announcements') },
    { label: t('dev.turnstileInteractive'), run: () => scenarios.auth('turnstileInteractive') },
    { label: t('dev.turnstileFails'), run: () => scenarios.auth('turnstileFails') },
    { label: t('dev.turnstileOff'), run: () => scenarios.auth('turnstileOff') },
    { label: t('dev.webSignInUnknown'), run: () => scenarios.auth('webSignInUnknown') },
    { label: t('dev.webSignInWaits'), run: () => scenarios.auth('webSignInWaits') },
    { label: t('dev.webSignInDenied'), run: () => scenarios.auth('webSignInDenied') },
    { label: t('dev.webSignInTimedOut'), run: () => scenarios.auth('webSignInTimedOut') },
    { label: t('dev.passkeysEmpty'), run: () => scenarios.auth('passkeysEmpty') },
  ];
  const updates = [
    { label: t('dev.updateNone'), run: () => scenarios.appUpdate('upToDate') },
    { label: t('dev.updateAvailable'), run: () => scenarios.appUpdate('available') },
    { label: t('dev.updateDownloading'), run: () => scenarios.appUpdate('downloading') },
    { label: t('dev.updateReady'), run: () => scenarios.appUpdate('ready') },
    { label: t('dev.updateFailed'), run: () => scenarios.appUpdate('failed') },
    { label: t('dev.updateInstallFails'), run: () => scenarios.appUpdate('installFails') },
    { label: t('dev.updateReadOnlyLocation'), run: () => relocate('readOnlyLocation') },
    { label: t('dev.updateMoveFails'), run: () => relocate('moveFails') },
    { label: t('dev.updateRequired'), run: () => scenarios.appUpdate('required') },
    { label: t('dev.updateWithChats'), run: () => void scenarios.chatsInProgress() },
  ];
  const organization = [
    { label: t('dev.orgNone'), run: () => scenarios.organization('none') },
    { label: t('dev.orgUserTier'), run: () => scenarios.organization('userTier') },
    { label: t('dev.orgSeated'), run: () => scenarios.organization('seated') },
    { label: t('dev.orgRepair'), run: () => scenarios.repairNextMarketplace() },
    { label: t('dev.orgAnswerInTerminal'), run: () => scenarios.answerInTerminal() },
  ];
  const worktree = [
    { label: t('dev.wtRepository'), run: () => scenarios.worktreeFolder('repository') },
    { label: t('dev.wtEmpty'), run: () => scenarios.worktreeFolder('empty') },
    { label: t('dev.wtNotIgnored'), run: () => scenarios.worktreeFolder('notIgnored') },
    { label: t('dev.wtNotRepository'), run: () => scenarios.worktreeFolder('notRepository') },
    { label: t('dev.wtFailNext'), run: () => scenarios.failNextWorktree() },
    { label: t('dev.wtWork'), run: () => scenarios.worktreeWork(true) },
    { label: t('dev.wtClean'), run: () => scenarios.worktreeWork(false) },
    { label: t('dev.wtFailRemoval'), run: () => scenarios.failNextWorktreeRemoval() },
  ];
  /** Words to type in a mock chat, and what each plays. */
  const chatScripts = [
    t('dev.chatSlow'),
    t('dev.chatVerySlow'),
    t('dev.chatTools'),
    t('dev.chatPermission'),
    t('dev.chatPlan'),
  ];
  const chat = [
    { label: t('dev.chatFailNextSubmit'), run: () => scenarios.failNextSubmit() },
    { label: t('dev.chatForgetFolders'), run: () => forgetFolderPrefs() },
  ];
  const values = [{ label: t('dev.mockCode'), value: MOCK_EMAIL_CODE }];
  const items = [
    { label: t('dev.dropConnection'), run: () => scenarios.dropConnection() },
    // Only the macOS shell waits on the keychain.
    ...(isWindows()
      ? []
      : [{ label: t('dev.keychainPrompt'), run: () => scenarios.keychainPrompt() }]),
    { label: t('dev.crash'), run: () => scenarios.crash() },
    { label: t('dev.failNextStart'), run: () => scenarios.failNextStart(3) },
    { label: t('dev.failNow'), run: () => scenarios.failNow(4) },
    { label: t('dev.requireRestart'), run: () => scenarios.requireRestart(1) },
    { label: t('dev.cutNetwork'), run: () => scenarios.cutNetwork(2) },
    { label: t('dev.signInEnded'), run: () => scenarios.signInEnded(1, true) },
    { label: t('dev.signInBack'), run: () => scenarios.signInEnded(1, false) },
    { label: t('dev.seatSignedOut'), run: () => scenarios.seatSignedOut(1, true) },
    { label: t('dev.seatSignedIn'), run: () => scenarios.seatSignedOut(1, false) },
    { label: t('dev.deliverAccount'), run: () => scenarios.deliverAccount() },
    { label: t('dev.failDelivery'), run: () => scenarios.failDelivery() },
    { label: t('dev.managedProxyDown'), run: () => scenarios.managedProxyReachable(false) },
    { label: t('dev.managedProxyUp'), run: () => scenarios.managedProxyReachable(true) },
    { label: t('dev.manageWithoutProxy'), run: () => scenarios.manageWithoutProxy(4) },
    { label: t('dev.mailboxExpiring'), run: () => scenarios.mailboxRenewal(1, 2) },
    { label: t('dev.mailboxExpired'), run: () => scenarios.mailboxRenewal(1, 0) },
    { label: t('dev.mailboxRenewed'), run: () => scenarios.mailboxRenewal(1, null) },
    { label: t('dev.copyRestricted'), run: () => scenarios.copyRestricted(2, true) },
    { label: t('dev.copyBlocked'), run: () => scenarios.copyBlocked(4, true) },
    {
      label: t('dev.copyAllowed'),
      run: () => {
        scenarios.copyRestricted(2, false);
        scenarios.copyBlocked(4, false);
      },
    },
    { label: t('dev.seatArchiveInspect'), run: () => scenarios.seatArchive('inspect') },
    { label: t('dev.seatArchiveImport'), run: () => scenarios.seatArchive('import') },
    { label: t('dev.seatArchiveOff'), run: () => scenarios.seatArchive(null) },
    { label: t('dev.idleStop'), run: () => scenarios.idleStop(2) },
    { label: t('dev.claudeReport'), run: () => scenarios.claudeReport(1) },
    { label: t('dev.publishSharePage'), run: () => scenarios.publishSharePage(1) },
    { label: t('dev.sharePagesDown'), run: () => scenarios.sharePagesReachable(false) },
    { label: t('dev.sharePagesUp'), run: () => scenarios.sharePagesReachable(true) },
    { label: t('dev.folderRefused'), run: () => scenarios.folderRefused(true) },
    { label: t('dev.folderAllowed'), run: () => scenarios.folderRefused(false) },
    { label: t('dev.heavyTraffic'), run: () => scenarios.heavyTraffic(1, true) },
    { label: t('dev.normalTraffic'), run: () => scenarios.heavyTraffic(1, false) },
    { label: t('dev.slowSetup'), run: () => scenarios.slowSetup(3) },
    { label: t('dev.guardHook'), run: () => scenarios.guardHook() },
    { label: t('dev.signInLink'), run: () => scenarios.signInLink(1) },
    { label: t('dev.resetFirstLaunch'), run: () => scenarios.resetToFirstLaunch() },
    {
      label: t('dev.introduceConversationSync'),
      run: () => scenarios.introduceConversationSync(),
    },
    {
      label: t('dev.conversationSyncFails'),
      run: () => scenarios.conversationSyncProblem(2, 'notMounted'),
    },
    {
      label: t('dev.conversationSyncMigration'),
      run: () => scenarios.conversationSyncProblem(1, 'migrationIncomplete'),
    },
    {
      label: t('dev.conversationSyncWell'),
      run: () => {
        scenarios.conversationSyncProblem(1, null);
        scenarios.conversationSyncProblem(2, null);
      },
    },
    {
      label: t('dev.requestQuit', { shortcut: shortcutLabel(SHORTCUTS.quit.display) }),
      run: () => scenarios.requestQuit(),
    },
    ...(canSimulateRelaunch()
      ? [
          {
            label: t('dev.relaunchApp'),
            run: () => void simulateRelaunch('plain', client, queryClient),
          },
        ]
      : []),
  ];
  return (
    <>
      <SettingsGroup title={t('dev.scenarios')}>
        {items.map((item) => (
          <SettingsRow key={item.label} label={item.label}>
            <Button size="small" onPress={item.run}>
              {t('dev.run')}
            </Button>
          </SettingsRow>
        ))}
      </SettingsGroup>
      <SettingsGroup title={t('dev.organization')}>
        {organization.map((item) => (
          <SettingsRow key={item.label} label={item.label}>
            <Button size="small" onPress={item.run}>
              {t('dev.run')}
            </Button>
          </SettingsRow>
        ))}
      </SettingsGroup>
      <SettingsGroup title={t('dev.worktree')}>
        {worktree.map((item) => (
          <SettingsRow key={item.label} label={item.label}>
            <Button size="small" onPress={item.run}>
              {t('dev.run')}
            </Button>
          </SettingsRow>
        ))}
      </SettingsGroup>
      <SettingsGroup title={t('dev.chatScripts')}>
        {chatScripts.map((label) => (
          <SettingsRow key={label} label={label} />
        ))}
        {chat.map((item) => (
          <SettingsRow key={item.label} label={item.label}>
            <Button size="small" onPress={item.run}>
              {t('dev.run')}
            </Button>
          </SettingsRow>
        ))}
      </SettingsGroup>
      <ChatBatchTwo scenarios={scenarios} />
      <SettingsGroup title={t('dev.membership')}>
        {membership.map((item) => (
          <SettingsRow key={item.label} label={item.label}>
            <Button size="small" onPress={item.run}>
              {t('dev.run')}
            </Button>
          </SettingsRow>
        ))}
      </SettingsGroup>
      <PhoneRemoteScenarios scenarios={scenarios} />
      <SettingsGroup title={t('dev.updates')}>
        {updates.map((item) => (
          <SettingsRow key={item.label} label={item.label}>
            <Button size="small" onPress={item.run}>
              {t('dev.run')}
            </Button>
          </SettingsRow>
        ))}
      </SettingsGroup>
      <SettingsGroup title={t('dev.mockValues')}>
        {values.map((item) => (
          <SettingsRow key={item.label} label={item.label}>
            <code className="mono selectable">{item.value}</code>
            <CopyButton size="small" onCopy={() => host.copyText(item.value)} />
          </SettingsRow>
        ))}
      </SettingsGroup>
    </>
  );
}
