import { useTranslation } from 'react-i18next';
import type { TeamRolePreset, WorkKind } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { PRESET_KINDS } from '../../dispatch/defaults';
import { KindPicker } from '../../dispatch/KindPicker';
import styles from './RoleEditorSheet.module.css';

const isSame = (first: readonly WorkKind[], second: readonly WorkKind[]) =>
  first.length === second.length && first.every((kind, index) => second[index] === kind);

/**
 * 「負責的工作」: the kinds a role covers, its main one first, which 監工's tasks are routed by.
 * A preset role can go back to its preset's kinds; 監工 covers none, and says so.
 */
export function RoleKindsField({
  isLead,
  preset,
  kinds,
  onChange,
}: {
  isLead: boolean;
  preset: TeamRolePreset | undefined;
  kinds: readonly WorkKind[];
  onChange: (kinds: WorkKind[]) => void;
}) {
  const { t } = useTranslation();
  const defaults = preset ? PRESET_KINDS[preset] : null;
  const isDefault = defaults === null ? kinds.length === 0 : isSame(kinds, defaults);
  return (
    <div className={styles.choice}>
      <div className={styles.choiceHead}>
        <span className={styles.legend}>{t('teamsDispatch.editor.kinds')}</span>
        {!isLead && defaults !== null && !isDefault && (
          <Button
            size="small"
            variant="plain"
            className={styles.reset}
            onPress={() => onChange([...defaults])}
          >
            {t('teamsDispatch.editor.reset')}
          </Button>
        )}
      </div>
      {isLead ? (
        <p className={styles.kindsNote}>{t('teamsDispatch.editor.lead')}</p>
      ) : (
        <>
          <KindPicker
            label={t('teamsDispatch.editor.kindsLabel')}
            value={kinds}
            marksMain
            onChange={onChange}
          />
          <p className={styles.kindsNote}>
            {kinds.length > 0
              ? t('teamsDispatch.editor.kindsHint')
              : t('teamsDispatch.editor.kindsNone')}
          </p>
        </>
      )}
    </div>
  );
}

/**
 * What `teams.setRoleKinds` takes for a role edited to `kinds`: nothing when they are what the
 * role has, `undefined` (back to its preset's) when they are the preset's again, else the list.
 */
export function kindsCall(
  role: { preset?: TeamRolePreset; kinds: readonly WorkKind[]; hasOwnKinds: boolean },
  kinds: readonly WorkKind[],
): { kinds?: WorkKind[] } | null {
  const defaults = role.preset ? PRESET_KINDS[role.preset] : null;
  if (defaults !== null && isSame(kinds, defaults)) return role.hasOwnKinds ? {} : null;
  return isSame(kinds, role.kinds) ? null : { kinds: [...kinds] };
}
