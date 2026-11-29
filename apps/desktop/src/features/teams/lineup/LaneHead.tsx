import type { TFunction } from 'i18next';
import { ArrowDown, ArrowUp, Ellipsis, Pencil, Trash2 } from 'lucide-react';
import { useId } from 'react';
import { Button, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { modelLabel } from '@/features/claudeChat/modelCatalog';
import { effortLabel } from '@/features/team/effortLabel';
import type { Team, TeamRole } from '@/ipc/types';
import { Tooltip } from '@/ui/Tooltip';
import { kindsOf } from '../dispatch/defaults';
import { CustomMark } from '../dispatch/Marks';
import { kindList, kindName } from '../dispatch/words';
import { RoleAvatar } from '../roles/RoleAvatar';
import { LEAD_ROLE, roleDuty, roleName, roleSummary } from '../roles/roleName';
import { ROLE_MODELS } from '../settings/roles/roleLine';
import styles from './LaneHead.module.css';
import { PlainItem, PlainMenu, PlainSeparator } from './PlainMenu';

/** 「預設 Opus 5.5 · 極高」: what the role's members run on unless they say otherwise. */
export function defaultWords(role: Pick<TeamRole, 'model' | 'effort'>, t: TFunction): string {
  const model = role.model ? modelLabel(role.model, ROLE_MODELS) : null;
  const effort = role.effort ? effortLabel(role.effort, t) : null;
  if (model && effort) return t('teamsSettings.lane.default', { model, effort });
  if (model) return t('teamsSettings.lane.defaultModel', { model });
  if (effort) return t('teamsSettings.lane.defaultEffort', { effort });
  return t('teamsSettings.lane.defaultNone');
}

/**
 * A lane's head: the role's tile, name and duty, and its default model and effort. Pressing it
 * edits the role; its menu moves it among the roles or deletes it (監工 stays first, always).
 */
export function LaneHead({
  team,
  role,
  onEdit,
  onMove,
  onRemove,
}: {
  team: Team;
  role: TeamRole;
  onEdit: () => void;
  onMove: (offset: -1 | 1) => void;
  onRemove: () => void;
}) {
  const { t } = useTranslation();
  const name = roleName(role, t);
  const isLead = role.id === LEAD_ROLE;
  const index = team.roles.findIndex((other) => other.id === role.id);
  const duty = roleDuty(role, t);
  const kindsId = useId();
  const kinds = kindsOf(role);
  const kindsLabel = [
    kinds.length > 0
      ? t('teamsDispatch.lane.kindsLabel', { kinds: kindList(kinds, t) })
      : t('teamsDispatch.lane.noKinds'),
    ...(role.hasOwnKinds ? [t('teamsDispatch.lane.custom')] : []),
  ].join(t('teamsDispatch.reason.join'));
  // Resting on the head shows the whole duty, and every kind the lane's line cuts short.
  const hint =
    duty === '' && kinds.length === 0 ? null : (
      <>
        {duty}
        {!isLead && kinds.length > 0 && (
          <span className={styles.hintKinds}>
            {t('teamsDispatch.lane.kindsLabel', { kinds: kindList(kinds, t) })}
          </span>
        )}
      </>
    );
  return (
    <div className={styles.head}>
      <Tooltip content={hint} placement="bottom start" isDisabled={hint === null}>
        <Button
          className={styles.edit}
          aria-label={t('teamsSettings.lane.edit', { name })}
          aria-describedby={isLead ? undefined : kindsId}
          onPress={onEdit}
        >
          <RoleAvatar team={team.id} role={role} size="xlarge" className={styles.tile} />
          <span className={styles.words}>
            <span className={styles.name}>{name}</span>
            <span className={styles.duty}>{roleSummary(role, t)}</span>
            <span className={styles.chip}>{defaultWords(role, t)}</span>
            {!isLead && (
              <span
                id={kindsId}
                className={styles.kinds}
                data-none={kinds.length === 0 || undefined}
              >
                <span className="visually-hidden">{kindsLabel}</span>
                <span aria-hidden="true" className={styles.kindsText}>
                  {kinds.length > 0 ? (
                    <>
                      <b>{kindName(kinds[0] as (typeof kinds)[number], t)}</b>
                      {kinds.length > 1 && ` · ${kindList(kinds.slice(1), t)}`}
                    </>
                  ) : (
                    t('teamsDispatch.lane.noKinds')
                  )}
                </span>
                {role.hasOwnKinds && <CustomMark className={styles.kindsMark} />}
              </span>
            )}
          </span>
        </Button>
      </Tooltip>
      <MenuTrigger>
        <Button className={styles.more} aria-label={t('teamsSettings.role.more', { name })}>
          <Ellipsis aria-hidden="true" />
        </Button>
        <PlainMenu
          aria-label={t('teamsSettings.role.more', { name })}
          placement="bottom end"
          onAction={(key) => {
            if (key === 'edit') onEdit();
            else if (key === 'up') onMove(-1);
            else if (key === 'down') onMove(1);
            else if (key === 'remove') onRemove();
          }}
        >
          <PlainItem id="edit" icon={<Pencil />}>
            {t('teamsSettings.role.edit')}
          </PlainItem>
          {!isLead && (
            <PlainItem id="up" icon={<ArrowUp />} isDisabled={index <= 1}>
              {t('teamsSettings.role.moveUp')}
            </PlainItem>
          )}
          {!isLead && (
            <PlainItem id="down" icon={<ArrowDown />} isDisabled={index >= team.roles.length - 1}>
              {t('teamsSettings.role.moveDown')}
            </PlainItem>
          )}
          {!isLead && <PlainSeparator />}
          {!isLead && (
            <PlainItem id="remove" icon={<Trash2 />} isDestructive>
              {t('teamsSettings.role.remove')}
            </PlainItem>
          )}
        </PlainMenu>
      </MenuTrigger>
    </div>
  );
}
