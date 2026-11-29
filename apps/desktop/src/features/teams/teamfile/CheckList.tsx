import { Plus, ShieldCheck } from 'lucide-react';
import { useLayoutEffect, useReducer, useRef, useState } from 'react';
import { Button } from 'react-aria-components';
import { Trans, useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import type { ApiError, Team, TeamCheckDef, TeamsProject } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { baseName } from '@/lib/paths';
import { showToast } from '@/ui/Toast';
import { useCheckListDraft } from '../settings/projects/checkListDraft';
import {
  checkIssues,
  draftOf,
  MAX_PROJECT_CHECKS,
  moved,
  type RefusalReason,
  withCheck,
  withCheckBack,
  withSettings,
} from '../settings/projects/checkListModel';
import { type SaveOutcome, useCheckListSave } from '../settings/projects/checkListSave';
import { escapedValues } from '../transValues';
import styles from './CheckList.module.css';
import { CheckListEditor } from './CheckListEditor';
import type { CheckSettings } from './CheckListPicks';
import { ReorderGrip, ReorderHint, useCheckListReorder } from './CheckListReorder';
import { CheckListRow } from './CheckListRow';
import { type FlushResult, usePendingEdit } from './pendingEdits';
import fileStyles from './TeamFile.module.css';

const KEY = 'teamsSettings.file.checkList';

/** A refused save, said where it belongs: on a row, on the check being edited, or the list. */
interface Refused {
  target: { row: string } | 'draft' | 'list';
  reason: RefusalReason | 'unknown' | 'full' | 'list';
}

/** Where the focus goes once the list shows what just happened. */
type FocusAfter = { edit: string } | 'add' | null;

/** Said once over the lists: who writes these commands, and where they run. */
export function CheckListSafety() {
  const { t } = useTranslation();
  return (
    <p className={styles.safety}>
      <ShieldCheck aria-hidden="true" />
      <span>{t(`${KEY}.safety`)}</span>
    </p>
  );
}

/**
 * A folder's check list (驗收清單): its checks in the order they run, each changed in place; a
 * check added, edited, removed (with an undo) or moved sends the whole list. Only the person
 * writes commands here; 監工 names them by id.
 */
export function CheckList({
  team,
  folder,
  project,
  isOnly,
}: {
  team: Team;
  folder: string;
  project: TeamsProject | undefined;
  isOnly: boolean;
}) {
  const { t } = useTranslation();
  const name = baseName(folder);
  const { save, latest, isSaving } = useCheckListSave(team, folder);
  const [order, setOrder] = useState<TeamCheckDef[] | null>(null);
  const moving = useRef(0);
  const [refused, setRefused] = useState<Refused | null>(null);
  const [failure, setFailure] = useState<ApiError | null>(null);
  const focusAfter = useRef<FocusAfter>(null);
  const [, redraw] = useReducer((count: number) => count + 1, 0);
  const box = useRef<HTMLOListElement>(null);
  const holder = useRef<HTMLDivElement>(null);
  const list = order ?? project?.checks ?? [];
  const draft = useCheckListDraft(list);
  const isFull = list.length >= MAX_PROJECT_CHECKS;

  useLayoutEffect(() => {
    const target = focusAfter.current;
    if (!target) return;
    const element = holder.current?.querySelector<HTMLElement>(
      target === 'add' ? '[data-check-add]' : `[data-check-edit="${CSS.escape(target.edit)}"]`,
    );
    if (!element) return;
    focusAfter.current = null;
    element.focus();
  });

  /** What a save came to, said where it belongs; `draftAt` is the edited check's place sent. */
  const settle = (outcome: SaveOutcome, draftAt?: number): FlushResult => {
    if (outcome.kind === 'saved' || outcome.kind === 'skipped') {
      if (outcome.kind === 'saved') {
        setRefused(null);
        setFailure(null);
      }
      return 'saved';
    }
    if (outcome.kind === 'failed') {
      setFailure(outcome.error);
      return 'failed';
    }
    setFailure(null);
    const { refusal, sent } = outcome;
    if (refusal.kind !== 'row') {
      setRefused({ target: draftAt === undefined ? 'list' : 'draft', reason: refusal.kind });
    } else if (refusal.index === draftAt) {
      setRefused({ target: 'draft', reason: refusal.reason });
    } else {
      const row = sent[refusal.index]?.id;
      setRefused({ target: row ? { row } : 'list', reason: refusal.reason });
    }
    return 'failed';
  };

  const patch = (id: string, change: Partial<CheckSettings>) =>
    void save((now) => {
      const at = now.findIndex((check) => check.id === id);
      return at < 0
        ? null
        : now.map((check, index) => (index === at ? withSettings(check, change) : check));
    }).then((outcome) => settle(outcome));

  /** The new order shows at once and stays until the last move on its way is kept. */
  const move = (from: number, to: number) => {
    const check = list[from];
    if (!check || from === to) return;
    setOrder(moved(list, from, to));
    moving.current += 1;
    void save((now) => {
      const at = now.findIndex((one) => one.id === check.id);
      return at < 0 ? null : moved(now, at, Math.min(to, now.length - 1));
    }).then((outcome) => {
      settle(outcome);
      moving.current -= 1;
      if (moving.current === 0) setOrder(null);
    });
  };

  const remove = async (check: TeamCheckDef) => {
    let before: TeamCheckDef[] = [];
    let at = -1;
    const outcome = await save((now) => {
      before = now;
      at = now.findIndex((one) => one.id === check.id);
      return at < 0 ? null : now.filter((one) => one.id !== check.id);
    });
    settle(outcome);
    if (outcome.kind !== 'saved') return;
    const next = outcome.sent[at] ?? outcome.sent[at - 1];
    focusAfter.current = next ? { edit: next.id } : 'add';
    redraw();
    const afterRemoval = outcome.sent;
    showToast({
      title: t(`${KEY}.removed`, { name: check.name ?? check.id }),
      action: {
        label: t('teamsSettings.file.undo'),
        onAction: () =>
          void save((now) => withCheckBack(now, afterRemoval, before, check, at)).then((back) => {
            if (back.kind === 'skipped') showToast({ title: t(`${KEY}.undoChanged`) });
            else settle(back);
          }),
      },
    });
  };

  const close = (focus: FocusAfter) => {
    focusAfter.current = focus;
    setRefused((last) => (last?.target === 'draft' ? null : last));
    draft.close();
  };

  const commit = async (): Promise<FlushResult> => {
    const { editing, candidate } = draft;
    if (!editing || !candidate) return 'saved';
    const focus: FocusAfter = editing.originalId === null ? 'add' : { edit: candidate.id };
    if (!draft.isChanged) {
      close(editing.originalId === null ? 'add' : { edit: editing.originalId });
      return 'saved';
    }
    const now = latest();
    if (editing.originalId === null && now.length >= MAX_PROJECT_CHECKS) {
      setRefused({ target: 'draft', reason: 'full' });
      return 'invalid';
    }
    const others = now.filter((one) => one.id !== editing.originalId).map((one) => one.id);
    if (checkIssues(candidate, others).length > 0) {
      draft.attempt();
      return 'invalid';
    }
    let index = -1;
    const outcome = await save((current) => {
      const kept = withCheck(current, editing.originalId, candidate);
      index = kept.index;
      return kept.list;
    });
    const result = settle(outcome, index);
    if (result === 'saved') close(focus);
    return result;
  };

  usePendingEdit(draft.isChanged, commit);

  const nameOf = (check: TeamCheckDef | undefined) => check?.name ?? check?.id ?? '';
  const reorder = useCheckListReorder({
    box,
    count: list.length,
    isDisabled: draft.editing !== null,
    nameAt: (index) => nameOf(list[index]),
    onMove: move,
  });
  const shown = reorder.lift ? moved(list, reorder.lift.from, reorder.lift.to) : list;
  const rows = useListMotion(shown, (check) => check.id);
  const isBusy = draft.editing !== null || reorder.lift !== null || reorder.drag !== null;
  const refusalWords = (reason: Refused['reason']) =>
    t(`${KEY}.refused.${reason}`, { max: MAX_PROJECT_CHECKS });

  const editor = (title: string) => (
    <CheckListEditor
      title={title}
      draft={draft.editing?.draft ?? draftOf()}
      idValue={draft.idValue}
      idPlaceholder={draft.suggestion}
      idNote={
        draft.isIdFixed
          ? t(`${KEY}.editor.idFixed`)
          : draft.original && draft.candidate && draft.candidate.id !== draft.original.id
            ? t(`${KEY}.editor.idRenamed`, { id: draft.original.id })
            : t(`${KEY}.editor.idHint`)
      }
      isIdFixed={draft.isIdFixed}
      isNew={draft.isNew}
      issues={draft.shownIssues}
      refusal={refused?.target === 'draft' ? refusalWords(refused.reason) : null}
      isSaving={isSaving}
      onChange={(change) => {
        draft.change(change);
        setRefused((last) => (last?.target === 'draft' ? null : last));
      }}
      onIdChange={draft.changeId}
      onSave={() => void commit()}
      onCancel={() => close(draft.editing?.originalId ? { edit: draft.editing.originalId } : 'add')}
    />
  );

  return (
    <div ref={holder} className={styles.list}>
      <div className={styles.listHead}>
        <p className={styles.title}>
          {isOnly ? (
            t(`${KEY}.title`)
          ) : (
            <Trans
              i18nKey={`${KEY}.titleIn`}
              values={escapedValues({ folder: name })}
              shouldUnescape
              components={{ b: <b /> }}
            />
          )}
        </p>
        <Button
          className={fileStyles.smallButton}
          data-check-add=""
          isDisabled={isFull || isBusy}
          aria-label={t(`${KEY}.addLabel`, { folder: name })}
          onPress={() => {
            setRefused(null);
            draft.startAdd();
          }}
        >
          <Plus aria-hidden="true" />
          {t(`${KEY}.add`)}
        </Button>
      </div>
      {list.length === 0 && !draft.isNew && <p className={styles.empty}>{t(`${KEY}.empty`)}</p>}
      <div className={styles.rowsBox}>
        <ol
          ref={box}
          className={styles.rows}
          aria-label={t(`${KEY}.listLabel`, { folder: name })}
          data-dragging={reorder.drag ? '' : undefined}
          {...rows.listProps}
        >
          {rows.entries.map((entry) => {
            const check = entry.item;
            const index = shown.indexOf(check);
            const isLifted = reorder.lift?.to === index && !entry.isExiting;
            const isDragged = reorder.drag?.from === index && !entry.isExiting;
            const isEditing = draft.editing?.originalId === check.id && !entry.isExiting;
            const rowRefusal =
              refused && typeof refused.target === 'object' && refused.target.row === check.id
                ? refusalWords(refused.reason)
                : null;
            return (
              <li
                key={entry.key}
                className={styles.rowItem}
                data-check-row={entry.isExiting ? undefined : check.id}
                data-dragging={isDragged || undefined}
                {...rows.rowProps(entry)}
              >
                {isEditing ? (
                  editor(t(`${KEY}.editor.editTitle`, { name: nameOf(check) }))
                ) : (
                  <CheckListRow
                    check={check}
                    isBusy={isBusy}
                    isLifted={isLifted || isDragged}
                    problem={rowRefusal}
                    grip={
                      list.length > 1 ? (
                        <ReorderGrip
                          label={t(`${KEY}.grip`, { name: nameOf(check) })}
                          isLifted={isLifted}
                          {...reorder.gripProps(index)}
                        />
                      ) : null
                    }
                    onChange={(change) => patch(check.id, change)}
                    onEdit={() => {
                      setRefused((last) =>
                        last && typeof last.target === 'object' && last.target.row === check.id
                          ? null
                          : last,
                      );
                      draft.startEdit(check);
                    }}
                    onRemove={() => void remove(check)}
                  />
                )}
              </li>
            );
          })}
        </ol>
        {reorder.drag?.line != null && (
          <span className={styles.line} style={{ top: reorder.drag.line }} aria-hidden="true" />
        )}
      </div>
      {draft.isNew && editor(t(`${KEY}.editor.newTitle`))}
      {(isFull || list.length > 1) && (
        <p className={styles.footnote}>
          {isFull ? t(`${KEY}.full`, { max: MAX_PROJECT_CHECKS }) : t(`${KEY}.order`)}
        </p>
      )}
      {refused?.target === 'list' && (
        <p className={fileStyles.danger} role="alert">
          {refusalWords(refused.reason)}
        </p>
      )}
      {failure && (
        <div role="alert" className={fileStyles.notice}>
          <ErrorNotice error={failure} title={t(`${KEY}.saveFailed`, { name })} />
        </div>
      )}
      {list.length > 1 && <ReorderHint id={reorder.hintId} />}
    </div>
  );
}
