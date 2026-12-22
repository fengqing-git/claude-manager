import { CircleCheck, CircleSlash, type LucideIcon, ScreenShare, Unplug } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { UserAvatar } from '@/features/membership/UserAvatar';
import { DeveloperBadge } from '@/features/store/badges';
import type { PluginGrant } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { Countdown } from './Countdown';
import styles from './GrantDialog.module.css';
import { GrantPluginIcon } from './GrantPluginIcon';
import { nameInTitle, namesOf } from './grantText';
import { useGrantAnswer } from './useGrantAnswer';
import { useGrants } from './useGrants';
import { useSecondsOf } from './useSecondsOf';

const TERMS = [
  ['can', CircleCheck],
  ['cannot', CircleSlash],
  ['always', Unplug],
] as const satisfies readonly (readonly [string, LucideIcon])[];

/** Who is asking to come in, and through what: the other side first, then the plugin. */
function Parties({ id, grant }: { id: string; grant: PluginGrant }) {
  const { plugin, peer, detail } = namesOf(grant);
  return (
    <ul className={styles.parties} id={id}>
      <li className={styles.party}>
        <UserAvatar user={{ id: grant.peerLabel, email: '', username: peer }} size={32} />
        <span className={styles.who}>
          <bdi className={styles.name} title={peer}>
            {peer}
          </bdi>
          {detail && (
            <bdi className={styles.detail} title={detail}>
              {detail}
            </bdi>
          )}
        </span>
      </li>
      <li className={styles.party}>
        <GrantPluginIcon plugin={grant.plugin} name={plugin} size={32} />
        <span className={styles.who}>
          <bdi className={styles.name} title={plugin}>
            {plugin}
          </bdi>
        </span>
        <DeveloperBadge tier="official" />
      </li>
    </ul>
  );
}

function Question({
  grant,
  isOpen,
  onAnswered,
}: {
  grant: PluginGrant;
  isOpen: boolean;
  onAnswered: () => void;
}) {
  const { t } = useTranslation();
  const baseId = useId();
  const { isAllowing, error, isSettling, press, allow, deny, leave } = useGrantAnswer(
    grant,
    isOpen,
    onAnswered,
  );
  // For the eyes only: a screen reader reads the button in focus as the dialog appears, and would
  // go on calling it unavailable once it no longer is.
  const look = { 'data-settling': isSettling || undefined };
  const { plugin, peer } = namesOf(grant);
  const until = Date.parse(grant.until);
  const now = useSecondsOf(until);
  const left = Math.max(0, Math.ceil((until - now) / 1000));
  return (
    <AlertDialog
      isOpen={isOpen}
      onOpenChange={(open) => {
        if (!open) leave();
      }}
      icon={<ScreenShare />}
      title={t('grants.ask.title', { plugin: nameInTitle(plugin), peer: nameInTitle(peer) })}
      describedBy={`${baseId}-parties ${baseId}-terms ${baseId}-timer`}
      hasFixedActions
      className={styles.modal}
      actions={() => (
        <>
          <Countdown
            id={`${baseId}-timer`}
            left={left}
            of={(until - Date.parse(grant.requestedAt)) / 1000}
          />
          <div className={styles.answers}>
            <Button {...look} onPressStart={press} onPress={deny} autoFocus>
              {t('grants.ask.deny')}
            </Button>
            <Button
              {...look}
              isDisabled={left === 0}
              isPending={isAllowing}
              onPressStart={press}
              onPress={allow}
            >
              {t('grants.ask.allow')}
            </Button>
          </div>
        </>
      )}
    >
      <Parties id={`${baseId}-parties`} grant={grant} />
      <ul className={styles.terms} id={`${baseId}-terms`}>
        {TERMS.map(([term, Icon]) => (
          <li key={term} className={styles.term}>
            <Icon aria-hidden="true" />
            {t(`grants.ask.${term}`)}
          </li>
        ))}
      </ul>
      {error && <ErrorNotice error={error} title={t('grants.ask.failed')} />}
    </AlertDialog>
  );
}

/**
 * Asks the person whether a plugin may let someone else operate this computer, each time it wants
 * to: there is no 「以後都允許」. Only this window of the app asks. Without an answer it is a no.
 */
export function GrantDialog() {
  const asking = useGrants().find(({ state }) => state === 'asking') ?? null;
  // Kept once answered, for the moment the dialog takes to leave.
  const [shown, setShown] = useState(asking);
  const [answered, setAnswered] = useState<string | null>(null);
  if (asking && asking !== shown) setShown(asking);
  if (!shown) return null;
  return (
    <Question
      key={shown.id}
      grant={shown}
      isOpen={asking !== null && asking.id !== answered}
      onAnswered={() => setAnswered(shown.id)}
    />
  );
}
