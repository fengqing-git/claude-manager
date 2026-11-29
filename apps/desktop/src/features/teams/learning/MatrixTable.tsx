import { CircleCheck, CircleDashed, CircleMinus, CircleX, Clock, History, X } from 'lucide-react';
import { type ReactNode, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { taskName } from '@/features/team/orders/taskTitle';
import type { TeamIntegration, TeamJob, WorkPlatform } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useFormat } from '@/lib/useFormat';
import { IconButton } from '@/ui/IconButton';
import integrationStyles from '../integration/Integration.module.css';
import { shortCommit } from '../integration/integrationModel';
import { TaskLink } from '../integration/TaskLink';
import { useTeamsNav } from '../useTeamsNav';
import { useWhen } from '../words';
import styles from './Matrix.module.css';
import { fixTaskFor } from './matrixFix';
import {
  type AwayRow,
  type MatrixRow,
  type MatrixSpot,
  type MatrixView,
  type SpotOutcome,
  spotKey,
  spotsOf,
} from './matrixModel';
import { spotLabel, spotOutcomeWord } from './matrixWords';
import { platformName } from './platforms';

const ICONS: Readonly<Record<SpotOutcome, ReactNode>> = {
  passed: <CircleCheck aria-hidden="true" />,
  failed: <CircleX aria-hidden="true" />,
  timed_out: <Clock aria-hidden="true" />,
  did_not_run: <CircleMinus aria-hidden="true" />,
  not_run: <CircleDashed aria-hidden="true" />,
};

/**
 * The matrix as a table: a row per check, a column per platform, each spot its latest result —
 * 通過, 沒過, 逾時, 沒跑, 還沒跑 — marked 「舊的」 when it ran before the branch's latest merge.
 * The project's own final checks follow under their own heading. A spot that ran opens its
 * output and exit code below the table.
 */
export function MatrixTable({
  view,
  checkName,
  integration,
  jobs,
}: {
  view: MatrixView;
  checkName: (id: string) => string;
  integration: TeamIntegration | undefined;
  jobs: readonly TeamJob[] | undefined;
}) {
  const { t } = useTranslation();
  const detailId = useId();
  const [openKey, setOpenKey] = useState<string | null>(null);
  const open = spotsOf(view).find((spot) => spotKey(spot) === openKey) ?? null;
  const toggle = (spot: MatrixSpot) =>
    setOpenKey((key) => (key === spotKey(spot) ? null : spotKey(spot)));
  const row = (each: MatrixRow) => (
    <MatrixTableRow
      key={each.check}
      row={each}
      columns={view.columns}
      name={checkName(each.check)}
      openKey={openKey}
      detailId={detailId}
      onToggle={toggle}
    />
  );
  return (
    <div className={styles.tableBox}>
      <table className={styles.table}>
        <caption className="visually-hidden">{t('teamsLearning.matrix.table.caption')}</caption>
        <colgroup>
          <col />
          {view.columns.map((platform) => (
            <col key={platform} className={styles.platformColumn} />
          ))}
        </colgroup>
        <thead>
          <tr>
            <th scope="col" className={styles.checkHead}>
              {t('teamsLearning.matrix.table.check')}
            </th>
            {view.columns.map((platform) => (
              <th key={platform} scope="col" className={styles.platformHead}>
                {platformName(platform)}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>{view.rows.map(row)}</tbody>
        {(view.projectRows.length > 0 || view.awayRows.length > 0) && (
          <tbody className={styles.projectGroup}>
            <tr>
              <th
                scope="rowgroup"
                colSpan={view.columns.length + 1}
                className={styles.groupHead}
                title={t('teamsLearning.matrix.table.projectHint')}
              >
                {t('teamsLearning.matrix.table.project')}
                <span className="visually-hidden">
                  {t('teamsLearning.matrix.table.projectHint')}
                </span>
              </th>
            </tr>
            {view.projectRows.map(row)}
            {view.awayRows.map((away) => (
              <AwayTableRow
                key={away.check}
                away={away}
                name={checkName(away.check)}
                span={view.columns.length}
              />
            ))}
          </tbody>
        )}
      </table>
      <div id={detailId}>
        <Collapse isOpen={open !== null}>
          {open && (
            <SpotDetail
              spot={open}
              name={checkName(open.check)}
              integration={integration}
              jobs={jobs}
              onClose={() => setOpenKey(null)}
            />
          )}
        </Collapse>
      </div>
    </div>
  );
}

function MatrixTableRow({
  row,
  columns,
  name,
  openKey,
  detailId,
  onToggle,
}: {
  row: MatrixRow;
  columns: readonly WorkPlatform[];
  name: string;
  openKey: string | null;
  detailId: string;
  onToggle: (spot: MatrixSpot) => void;
}) {
  const { t } = useTranslation();
  return (
    <tr className={styles.row}>
      <th scope="row" className={styles.rowHead}>
        <span className={styles.rowName}>
          <span
            className={styles.checkName}
            data-id={name === row.check ? '' : undefined}
            title={name}
          >
            {name}
          </span>
          {name !== row.check && (
            <code className={styles.checkId} title={row.check}>
              {row.check}
            </code>
          )}
        </span>
      </th>
      {columns.map((platform) => {
        const spot = row.spots[platform];
        return (
          <td key={platform} className={styles.cell}>
            {spot ? (
              <SpotView
                spot={spot}
                name={name}
                isOpen={openKey === spotKey(spot)}
                detailId={detailId}
                onToggle={() => onToggle(spot)}
              />
            ) : (
              <span className={styles.skip}>
                <span aria-hidden="true">—</span>
                <span className="visually-hidden">
                  {t('teamsLearning.matrix.table.skipped', { platform: platformName(platform) })}
                </span>
              </span>
            )}
          </td>
        );
      })}
    </tr>
  );
}

/**
 * A project's final check this computer cannot run (a Windows one on a Mac): skipped, as phase 2
 * skips it, and not counted — said quietly across the platforms.
 */
function AwayTableRow({ away, name, span }: { away: AwayRow; name: string; span: number }) {
  const { t } = useTranslation();
  const hint = t('teamsLearning.matrix.table.awayHint', { platform: platformName(away.platform) });
  return (
    <tr className={styles.row} data-away="">
      <th scope="row" className={styles.rowHead}>
        <span className={styles.rowName}>
          <span
            className={styles.checkName}
            data-id={name === away.check ? '' : undefined}
            title={name}
          >
            {name}
          </span>
          {name !== away.check && (
            <code className={styles.checkId} title={away.check}>
              {away.check}
            </code>
          )}
        </span>
      </th>
      <td colSpan={span} className={styles.cell}>
        <span className={styles.away} title={hint}>
          {t('teamsLearning.matrix.table.away')}
          <span className="visually-hidden">{hint}</span>
        </span>
      </td>
    </tr>
  );
}

/** One spot: its outcome as a word; one that ran is a button that opens what it printed. */
function SpotView({
  spot,
  name,
  isOpen,
  detailId,
  onToggle,
}: {
  spot: MatrixSpot;
  name: string;
  isOpen: boolean;
  detailId: string;
  onToggle: () => void;
}) {
  const { t } = useTranslation();
  const label = spotLabel(spot, name, t);
  const inner = (
    <>
      <span className={styles.spotIcon}>{ICONS[spot.outcome]}</span>
      <span className={styles.spotWord}>{spotOutcomeWord(spot, t)}</span>
      {spot.isStale && (
        <span className={styles.staleTag}>
          <History aria-hidden="true" />
          {t('teamsLearning.matrix.table.stale')}
        </span>
      )}
    </>
  );
  if (!spot.result) {
    return (
      <span
        className={styles.spot}
        data-outcome={spot.outcome}
        title={t('teamsLearning.matrix.table.notYetHint')}
      >
        <span aria-hidden="true" className={styles.spotInner}>
          {inner}
        </span>
        <span className="visually-hidden">{label}</span>
      </span>
    );
  }
  return (
    <button
      type="button"
      className={styles.spot}
      data-outcome={spot.outcome}
      data-stale={spot.isStale || undefined}
      data-open={isOpen || undefined}
      aria-label={label}
      aria-expanded={isOpen}
      aria-controls={detailId}
      title={
        spot.isStale
          ? t('teamsLearning.matrix.table.staleHint', { commit: shortCommit(spot.result.commit) })
          : undefined
      }
      onClick={onToggle}
    >
      <span className={styles.spotInner}>{inner}</span>
    </button>
  );
}

/** What a spot's run left: how it ended, when and on which commit, and the end of its output. */
function SpotDetail({
  spot,
  name,
  integration,
  jobs,
  onClose,
}: {
  spot: MatrixSpot;
  name: string;
  integration: TeamIntegration | undefined;
  jobs: readonly TeamJob[] | undefined;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const format = useFormat();
  const go = useTeamsNav();
  const result = spot.result;
  if (!result) return null;
  const took = Date.parse(result.endedAt) - Date.parse(result.startedAt);
  const facts = [
    spotOutcomeWord(spot, t),
    result.exitCode !== undefined && result.outcome !== 'passed'
      ? t('teamsLearning.matrix.detail.exit', { code: result.exitCode })
      : null,
    Number.isFinite(took) && took > 0 ? format.duration(took) : null,
    t('teamsLearning.matrix.detail.ran', {
      time: when.clock(result.endedAt),
      commit: shortCommit(result.commit),
    }),
  ].filter((fact): fact is string => fact !== null);
  const isFailed = !spot.isStale && (spot.outcome === 'failed' || spot.outcome === 'timed_out');
  const fix = isFailed ? fixTaskFor(integration, jobs, spot.platform) : undefined;
  const title = `${platformName(spot.platform)} · ${name}`;
  return (
    <section
      className={styles.detail}
      data-outcome={spot.outcome}
      aria-label={t('teamsLearning.matrix.detail.label', {
        platform: platformName(spot.platform),
        check: name,
      })}
    >
      <div className={styles.detailHead}>
        <span className={styles.spotIcon} data-outcome={spot.outcome}>
          {ICONS[spot.outcome]}
        </span>
        <span className={styles.detailTitle} title={title}>
          {title}
        </span>
        <span className={styles.detailFacts}>{facts.join(' · ')}</span>
        <IconButton
          label={t('teamsLearning.matrix.detail.close')}
          icon={<X />}
          size="small"
          className={styles.detailClose}
          onPress={onClose}
        />
      </div>
      {spot.isStale && (
        <p className={styles.staleNote}>
          <History aria-hidden="true" />
          {t('teamsLearning.matrix.table.staleHint', { commit: shortCommit(result.commit) })}
        </p>
      )}
      {result.output.trim() === '' ? (
        <p className={integrationStyles.quietLine}>{t('teamsLearning.matrix.detail.noOutput')}</p>
      ) : (
        <pre className={styles.output}>{result.output}</pre>
      )}
      {fix && (
        <TaskLink
          job={fix.id}
          title={fix.title}
          label={t('teamsLearning.matrix.detail.fixBy', { title: taskName(t, fix.title) })}
          onOpen={() => go({ job: fix.id }, { push: true })}
        />
      )}
    </section>
  );
}
