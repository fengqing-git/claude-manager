import type { TFunction } from 'i18next';
import { Pencil, RefreshCw, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { toApiError } from '@/ipc/errors';
import { useAgentMutation, useRemoveAgent } from '@/ipc/mutations';
import type { ApiError, HostAgent } from '@/ipc/types';
import { tildePath } from '@/lib/paths';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import { showToast } from '@/ui/Toast';
import { AgentGlyph } from '../people/AgentGlyph';
import { kindLabel } from '../people/agentKind';
import styles from './ProjectSheet.module.css';

/** The kind, unless the name already says it (「Codex」 is a Codex). */
function kindNote(agent: HostAgent, t: TFunction): string | null {
  const label = kindLabel(agent, t);
  return agent.name.trim().toLowerCase() === label.toLowerCase() ? null : label;
}

/** An agent on this computer: what it is, or why it cannot run; changed, checked, removed here. */
export function AgentRow({ agent, onEdit }: { agent: HostAgent; onEdit: () => void }) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const [isAsking, setAsking] = useState(false);
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  const { name } = agent;
  const check = useAgentMutation('team.checkAgent', {
    onSuccess: (checked) =>
      showToast(
        checked.problem
          ? {
              title: t('crewLineup.agent.checkProblem', { name }),
              description: checked.problem,
              tone: 'warn',
            }
          : { title: t('crewLineup.agent.checkOk', { name }), tone: 'success' },
      ),
    onError: (error) => showError(error),
  });
  const remove = useRemoveAgent({
    onSuccess: () => setAsking(false),
    onError: (error) => setRefusal(toApiError(error)),
  });
  return (
    <div className={styles.row}>
      <AgentGlyph kind={agent.kind} cli={agent.cli} size="medium" />
      <span className={styles.rowText}>
        <span className={styles.rowName}>{name}</span>
        <span className={styles.rowSub} data-problem={agent.problem ? '' : undefined}>
          {agent.problem ??
            [kindNote(agent, t), agent.version, agent.codexHome && tildePath(agent.codexHome)]
              .filter(Boolean)
              .join(' · ')}
        </span>
      </span>
      <span className={styles.rowActions}>
        {agent.problem && (
          <IconButton
            label={t('crewLineup.agent.check')}
            icon={<RefreshCw />}
            size="small"
            isDisabled={check.isPending}
            onPress={() => check.mutate({ agent: agent.id })}
          />
        )}
        <IconButton
          label={t('crewLineup.project.editAgent', { name })}
          icon={<Pencil />}
          size="small"
          onPress={onEdit}
        />
        <IconButton
          label={t('crewLineup.agent.remove', { name })}
          icon={<Trash2 />}
          size="small"
          onPress={() => setAsking(true)}
        />
      </span>
      <AlertDialog
        isOpen={isAsking}
        onOpenChange={(isOpen) => {
          setAsking(isOpen);
          if (!isOpen) setRefusal(null);
        }}
        tone="danger"
        icon={<Trash2 />}
        title={t('crewLineup.agent.removeTitle', { name })}
        isDismissable={!remove.isPending}
        actions={(close) => (
          <>
            <Button onPress={close} isDisabled={remove.isPending}>
              {t('common.cancel')}
            </Button>
            <Button
              variant="destructive"
              isPending={remove.isPending}
              onPress={() => remove.mutate({ agent: agent.id })}
            >
              {t('crewLineup.agent.removeConfirm')}
            </Button>
          </>
        )}
      >
        <p>{t('crewLineup.agent.removeBody')}</p>
        {refusal && <ErrorNotice error={refusal} title={t('crewLineup.agent.removeRefused')} />}
      </AlertDialog>
    </div>
  );
}
