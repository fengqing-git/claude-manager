import type { TFunction } from 'i18next';
import { useContext } from 'react';
import { useTranslation } from 'react-i18next';
import { type DialogRequest, useDialogs } from '@/app/dialogs';
import { awaitsAgySignIn } from '@/features/agyAccount/agyModel';
import { awaitsCodexSignIn } from '@/features/codexAccount/codexModel';
import { enginesOf, isKeyDeclined, needOf, resolveEngine } from '@/features/engines/engineModel';
import { withDeclinedKey } from '@/features/engines/engineText';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstanceBySlot } from '@/ipc/queries';
import type { InstanceView, Provider } from '@/ipc/types';
import { outOfReach, signInRequest } from '../engine/keyInUse';
import { ChatButton } from '../kit/ChatButton';
import { providerName } from '../provider';
import { ReadOnlyContext } from '../stopped/readOnly';
import styles from './SessionCard.module.css';

/** Where the person signs in to each agent of an account; null once somebody has. */
const WAYS: Record<Provider, (view: InstanceView) => DialogRequest | null> = {
  claude: ({ instance, status }) => {
    const engines = enginesOf(status);
    const engine = resolveEngine(engines, undefined, instance.engine);
    return needOf(engines, engine) && signInRequest(engines, engine, instance.id);
  },
  codex: (view) =>
    awaitsCodexSignIn(view) ? { kind: 'codexSignIn', instanceId: view.instance.id } : null,
  antigravity: (view) =>
    awaitsAgySignIn(view) ? { kind: 'agySignIn', instanceId: view.instance.id } : null,
};

/** `said`, with a key the person declined, or in its place what an account has that is of no use. */
const WHYS: Record<Provider, (t: TFunction, view: InstanceView, said: string) => string> = {
  claude: (t, { instance, status }, said) => {
    const engines = enginesOf(status);
    const engine = resolveEngine(engines, undefined, instance.engine);
    if (engine === 'cli' && isKeyDeclined(engines)) return withDeclinedKey(t, said);
    const unusable = outOfReach(engines, engine);
    return unusable ? t(`engine.known.${unusable}`) : said;
  },
  codex: (_t, _view, said) => said,
  antigravity: (_t, _view, said) => said,
};

/** Why `agent` had no sign-in to start a sub-session with: `said`, unless more is known of it. */
export function WhySignedOut({
  tabId,
  agent,
  said,
}: {
  tabId: string;
  agent: Provider;
  said: string;
}) {
  const { t } = useTranslation();
  const slot = useTerminalStore((state) => state.tabs[tabId]?.slot);
  const view = useInstanceBySlot(slot ?? -1);
  return view ? WHYS[agent](t, view, said) : said;
}

/** The way to sign in to the agent a sub-session could not start for, as long as that is needed. */
export function SignInWay({ tabId, agent }: { tabId: string; agent: Provider }) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const isReadOnly = useContext(ReadOnlyContext);
  const slot = useTerminalStore((state) => state.tabs[tabId]?.slot);
  const view = useInstanceBySlot(slot ?? -1);
  const way = view && !isReadOnly ? WAYS[agent](view) : null;
  if (!way) return null;
  return (
    <span className={styles.recordEnd}>
      <ChatButton size="small" onPress={() => dialogs.open(way)}>
        {t('subSession.record.signIn', { agent: providerName(agent) })}
      </ChatButton>
    </span>
  );
}
