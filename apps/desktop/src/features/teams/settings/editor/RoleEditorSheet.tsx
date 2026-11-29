import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { EFFORTS, MORE_MODELS } from '@/features/claudeChat/modelCatalog';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { kindsOf } from '@/features/teams/dispatch/defaults';
import { LEAD_ROLE, roleName } from '@/features/teams/roles/roleName';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { ApiError, Team, TeamRole } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
import { Sheet } from '@/ui/Sheet';
import { TextArea } from '@/ui/TextArea';
import { TextField } from '@/ui/TextField';
import { EffortPicker, ModelPicker } from '../../lineup/ChoicePickers';
import { MAX_ROLE_DUTY_BYTES, MAX_ROLE_NAME_CHARS, MAX_TEAM_ROLES } from '../limits';
import { refusedLine, secretLines } from '../memory/memoryModel';
import { ROLE_MODELS } from '../roles/roleLine';
import { writeTeam } from '../teamMutations';
import { AvatarPicker } from './AvatarPicker';
import styles from './RoleEditorSheet.module.css';
import { kindsCall, RoleKindsField } from './RoleKindsField';
import { RoleRulesField } from './RoleRulesField';
import {
  draftOf,
  draftProblems,
  NEW_ROLE,
  newRoleCall,
  type RoleDraft,
  updateRoleCall,
} from './roleDraft';
import { roleImageCall } from './rolePicture';
import { ROLE_TEMPLATES } from './templates';

const asOption = (model: { value: string; name: string }) => ({
  value: model.value,
  label: model.name,
  efforts: EFFORTS,
});
const isOlder = (value: string) => MORE_MODELS.some((model) => model.value === value);
const MAIN_MODELS = ROLE_MODELS.filter((model) => !isOlder(model.value)).map(asOption);
const OLDER_MODELS = ROLE_MODELS.filter((model) => isOlder(model.value)).map(asOption);

/**
 * 新增角色 or 編輯角色: its face, name, what it does (put into its members' instructions), the
 * model and effort its tasks use unless a member or the task names one, and how it hands tasks
 * over when it decides that for itself. A new role can start from a template.
 */
export function RoleEditorSheet({
  team,
  role,
  isOpen,
  onOpenChange,
  onCreated,
}: {
  team: Team;
  /** The role to change; a new one without it. */
  role?: TeamRole;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  onCreated: (role: string) => void;
}) {
  const { t } = useTranslation();
  const daemon = useDaemon();
  const queryClient = useQueryClient();
  const [draft, setDraft] = useState<RoleDraft>(() => (role ? draftOf(role, t) : NEW_ROLE));
  const [isChecked, setChecked] = useState(false);
  const [isSaving, setSaving] = useState(false);
  const [refusal, setRefusal] = useState<{ error: ApiError; isPicture: boolean } | null>(null);
  /** A new role already made, whose picture was refused: saving again only sends the picture. */
  const [madeId, setMadeId] = useState<string | null>(null);
  const isNew = role === undefined;
  // A daemon older than dispatch routes by named roles only: it keeps no kinds.
  const routesByKind = team.dispatch !== undefined;
  const isFull = isNew && team.roles.length >= MAX_TEAM_ROLES;
  const problems = isChecked ? draftProblems(draft) : {};
  // The duty goes into every member's instructions: a line like a key or password is named.
  const secretLine = secretLines(draft.duty, 1)[0] ?? null;
  const close = () => onOpenChange(false);
  const set = (patch: Partial<RoleDraft>) => {
    setRefusal(null);
    setDraft((current) => {
      const next = { ...current, ...patch };
      // Words changed by hand are no longer the template's.
      const isOwnWords = patch.name !== undefined || patch.duty !== undefined;
      return isOwnWords && !('template' in patch) ? { ...next, template: null } : next;
    });
  };
  const problem = (field: string) => {
    const found = problems[field];
    return found
      ? t(`teamsSettings.editor.problems.${found}`, {
          max: field === 'name' ? MAX_ROLE_NAME_CHARS : MAX_ROLE_DUTY_BYTES,
        })
      : undefined;
  };

  const save = async () => {
    setChecked(true);
    setRefusal(null);
    if (Object.keys(draftProblems(draft)).length > 0 || isFull || secretLine !== null) return;
    setSaving(true);
    let id = role?.id ?? madeId ?? undefined;
    try {
      if (madeId) {
        // Made already: only its picture is left to send.
      } else if (role) {
        writeTeam(
          queryClient,
          await daemon.call('teams.updateRole', updateRoleCall(team.id, role, draft, t)),
        );
        const kinds =
          role.id === LEAD_ROLE || !routesByKind
            ? null
            : kindsCall(
                {
                  preset: role.preset,
                  kinds: kindsOf(role),
                  hasOwnKinds: role.hasOwnKinds === true,
                },
                draft.kinds,
              );
        if (kinds) {
          writeTeam(
            queryClient,
            await daemon.call('teams.setRoleKinds', { team: team.id, role: role.id, ...kinds }),
          );
        }
      } else {
        const before = new Set(team.roles.map((other) => other.id));
        const made = await daemon.call(
          'teams.addRole',
          newRoleCall(team.id, routesByKind ? draft : { ...draft, kinds: [] }),
        );
        writeTeam(queryClient, made);
        id = made.roles.find((other) => !before.has(other.id))?.id;
        if (id) setMadeId(id);
      }
    } catch (error) {
      setRefusal({ error: toApiError(error), isPicture: false });
      setSaving(false);
      return;
    }
    const chosen = draft.kind === 'image' ? draft.chosen : null;
    if (chosen && id) {
      try {
        const call = await roleImageCall(team.id, id, chosen.picture, chosen.rect, chosen.preview);
        writeTeam(queryClient, await daemon.call('teams.setRoleImage', call));
      } catch (error) {
        // The role is kept; only its picture was not. Saying so leaves the editor open on it.
        setRefusal({ error: toApiError(error), isPicture: true });
        setSaving(false);
        if (isNew && id && !madeId) onCreated(id);
        return;
      }
    }
    setSaving(false);
    if (isNew && id && !madeId) onCreated(id);
    close();
  };

  const presetName = role?.preset ? t(`teamsPresets.${role.preset}.name`) : null;
  const presetDuty = role?.preset ? t(`teamsPresets.${role.preset}.duty`) : null;
  const title = role
    ? t('teamsSettings.editor.editTitle', { name: roleName(role, t) })
    : t('teamsSettings.editor.newTitle');

  return (
    <Sheet
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      size="large"
      title={title}
      isDismissable={false}
      className={styles.sheet}
      footer={() => (
        <>
          <span className={styles.footHint}>
            {isNew ? t('teamsSettings.editor.footHint') : t('teamsSettings.editor.editHint')}
          </span>
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button
            variant="primary"
            isPending={isSaving}
            isDisabled={isFull}
            onPress={() => void save()}
          >
            {isNew ? t('teamsSettings.editor.create') : t('common.save')}
          </Button>
        </>
      )}
    >
      <form
        className={styles.form}
        onSubmit={(event) => {
          event.preventDefault();
          void save();
        }}
      >
        <AvatarPicker
          team={team.id}
          draft={draft}
          problem={problems.text ?? problems.image}
          onChange={set}
        />
        <TextField
          label={t('teamsSettings.editor.name')}
          placeholder={t('teamsSettings.editor.namePlaceholder')}
          value={draft.name}
          onChange={(name) => set({ name })}
          errorMessage={problem('name')}
          size="large"
          autoFocus={isNew}
        />
        {isNew && (
          <fieldset className={styles.templates}>
            <legend className={styles.legend}>{t('teamsSettings.editor.templates')}</legend>
            <div className={styles.chips}>
              {ROLE_TEMPLATES.map((template) => {
                const isPicked = draft.template === template.id;
                return (
                  <Button
                    key={template.id}
                    size="small"
                    variant={isPicked ? 'primary' : 'secondary'}
                    aria-pressed={isPicked}
                    className={classNames(styles.chip)}
                    onPress={() =>
                      set({
                        template: template.id,
                        name: t(`teamsPresets.templates.${template.id}.name`),
                        duty: t(`teamsPresets.templates.${template.id}.duty`),
                        kind: draft.kind === 'image' ? 'image' : 'icon',
                        icon: template.icon,
                        color: template.color,
                        model: template.model,
                        effort: template.effort,
                        kinds: [...template.kinds],
                      })
                    }
                  >
                    {t(`teamsPresets.templates.${template.id}.name`)}
                  </Button>
                );
              })}
            </div>
          </fieldset>
        )}
        <div className={styles.dutyField}>
          <TextArea
            label={t('teamsSettings.editor.duty')}
            description={
              presetDuty !== null && draft.duty.trim() !== presetDuty
                ? t('teamsSettings.editor.dutyChanged')
                : t('teamsSettings.editor.dutyHint')
            }
            placeholder={t('teamsSettings.editor.dutyPlaceholder')}
            rows={4}
            value={draft.duty}
            onChange={(duty) => set({ duty })}
            errorMessage={
              problem('duty') ??
              (secretLine === null ? undefined : t('teams.editor.dutySecret', { line: secretLine }))
            }
          />
          {presetDuty !== null && draft.duty.trim() !== presetDuty && (
            <Button
              size="small"
              variant="plain"
              className={styles.reset}
              onPress={() => set({ duty: presetDuty })}
            >
              {t('teamsSettings.editor.resetDuty')}
            </Button>
          )}
        </div>
        {presetName !== null && draft.name.trim() !== presetName && (
          <p className={styles.presetNote}>
            {t('teamsSettings.editor.presetName', { name: presetName })}
          </p>
        )}
        {routesByKind && (
          <RoleKindsField
            isLead={role?.id === LEAD_ROLE}
            preset={role?.preset}
            kinds={draft.kinds}
            onChange={(kinds) => set({ kinds })}
          />
        )}
        <div className={styles.choice}>
          <div className={styles.choiceHead}>
            <span className={styles.legend}>{t('teamsSettings.editor.model')}</span>
            {role?.id === LEAD_ROLE && (
              <span className={styles.aside}>{t('teamsSettings.editor.leadModel')}</span>
            )}
          </div>
          <ModelPicker
            label={t('teamsSettings.editor.model')}
            follow={{ label: t('teamsSettings.editor.memberDefault'), detail: null }}
            main={MAIN_MODELS}
            more={OLDER_MODELS}
            value={draft.model || null}
            onChange={(model) => set({ model: model ?? '' })}
          />
        </div>
        <div className={styles.choice}>
          <div className={styles.choiceHead}>
            <span className={styles.legend}>{t('teamsSettings.editor.effort')}</span>
            {draft.effort ? (
              <Button
                size="small"
                variant="plain"
                className={styles.reset}
                onPress={() => set({ effort: '' })}
              >
                {t('teamsSettings.editor.effortReset')}
              </Button>
            ) : (
              <span className={styles.aside}>{t('teamsSettings.editor.effortNone')}</span>
            )}
          </div>
          <EffortPicker
            label={t('teamsSettings.editor.effort')}
            efforts={EFFORTS}
            value={draft.effort || null}
            followed={null}
            onChange={(effort) => set({ effort })}
          />
        </div>
        <RoleRulesField
          isLead={role?.id === LEAD_ROLE}
          team={team.rules}
          rules={draft.rules}
          onChange={(rules) => set({ rules })}
        />
        {isFull && (
          <p className={styles.error} role="alert">
            {t('teamsSettings.editor.full', { max: MAX_TEAM_ROLES })}
          </p>
        )}
        {refusal && (
          <div role="alert">
            {refusedLine(refusal.error) !== null ? (
              // A line of the duty looks like a key or password: which one, as the memory says.
              <p className={styles.error}>
                {t('teams.editor.dutySecret', { line: refusedLine(refusal.error) ?? 0 })}
              </p>
            ) : (
              <ErrorNotice
                error={refusal.error}
                title={
                  refusal.isPicture
                    ? t('teamsSettings.editor.pictureRefused')
                    : t('teamsSettings.editor.refused')
                }
              />
            )}
          </div>
        )}
        <button type="submit" hidden />
      </form>
    </Sheet>
  );
}
