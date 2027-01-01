import { SelectionIndicator, ToggleButton, ToggleButtonGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { CLAUDE_ENGINES, enginesOf, resolveEngine } from '@/features/engines/engineModel';
import { engineStateText, engineWho } from '@/features/engines/engineText';
import { useInstanceById } from '@/ipc/queries';
import type { ClaudeEngine, InstanceId, InstanceView } from '@/ipc/types';
import { outOfReach, saidInstead } from '../../model/signIns';
import styles from './EngineControl.module.css';
import choice from './SpeedControl.module.css';

const FOLLOW = '__follow__';

/** Which of its account's sign-ins a card works with: the account's own choice, or one of its own. */
export function EngineControl({
  account,
  ...props
}: {
  account: InstanceId;
  /** `undefined` follows the account. */
  value: ClaudeEngine | undefined;
  onChange: (engine: ClaudeEngine | undefined) => void;
}) {
  const view = useInstanceById(account);
  if (!view) return null;
  // One sign-in for both: nothing to choose, unless it was chosen before.
  if (enginesOf(view.status).isOneSignIn && props.value === undefined) return null;
  return <Choices {...props} view={view} />;
}

function Choices({
  view,
  value,
  onChange,
}: {
  view: InstanceView;
  value: ClaudeEngine | undefined;
  onChange: (engine: ClaudeEngine | undefined) => void;
}) {
  const { t } = useTranslation();
  const engines = enginesOf(view.status);
  const inUse = resolveEngine(engines, value, view.instance.engine);
  const who = engineWho(t, engines[inUse]) ?? engineStateText(t, engines, inUse).text;
  const trouble = saidInstead(outOfReach(engines, inUse));
  return (
    <div className={choice.speed}>
      <span className={choice.name} aria-hidden="true">
        {t('engine.crew.label')}
      </span>
      <ToggleButtonGroup
        aria-label={t('engine.crew.label')}
        className={choice.group}
        selectionMode="single"
        disallowEmptySelection
        selectedKeys={[value ?? FOLLOW]}
        onSelectionChange={(keys) => {
          const [key] = keys;
          if (key !== undefined) onChange(CLAUDE_ENGINES.find((each) => each === key));
        }}
      >
        {[
          { id: FOLLOW, label: t('engine.crew.follow') },
          ...CLAUDE_ENGINES.map((id) => ({ id, label: t(`engine.name.${id}`) })),
        ].map(({ id, label }) => (
          <ToggleButton key={id} id={id} className={choice.choice}>
            <SelectionIndicator className={choice.thumb} />
            <span className={choice.label}>{label}</span>
          </ToggleButton>
        ))}
      </ToggleButtonGroup>
      <p className={styles.who}>
        {trouble
          ? t(`crew.state.problem.${trouble}`)
          : [value === undefined ? t(`engine.name.${inUse}`) : null, who]
              .filter(Boolean)
              .join(' · ')}
      </p>
    </div>
  );
}
