import { Bot } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useOpenWebLink } from '@/features/accounts/browser/webLinks';
import type { ToolChild } from '@/features/claudeChat/chatModel';
import { DotsSpinner } from '@/features/claudeChat/kit/DotsSpinner';
import { ICON_SM } from '@/features/claudeChat/kit/icons';
import { Markdown } from '@/features/claudeChat/Markdown';
import { modelLabel } from '@/features/claudeChat/modelCatalog';
import { ThinkingRow } from '@/features/claudeChat/ThinkingRow';
import { toolTitle } from '@/features/claudeChat/toolActivity';
import { isQuietTool } from '@/features/claudeChat/toolSummary';
import { CallMeta } from '@/features/claudeChat/tools/CallMeta';
import { RowHead } from '@/features/claudeChat/tools/RowHead';
import { ToolRow } from '@/features/claudeChat/tools/ToolRow';
import { useHost } from '@/ipc/DaemonProvider';
import { CLAUDE_MODELS } from '../lineup/model/choices';
import styles from './LiveRows.module.css';
import type { SubagentStep } from './liveModel';

function field(input: unknown, key: string): string | null {
  const value =
    typeof input === 'object' && input !== null
      ? (input as Record<string, unknown>)[key]
      : undefined;
  return typeof value === 'string' && value.trim() !== '' ? value.trim() : null;
}

/** The model a subagent was asked to use; null when it goes on with its helper's. */
function modelOf(input: unknown): string | null {
  const model = field(input, 'model');
  return model && model !== 'inherit' ? modelLabel(model, CLAUDE_MODELS) : null;
}

/**
 * A subagent the helper started, on one line like any call: what it is for, the model it was
 * given, and how far it got.
 * Opened, its instructions, every step it took in the tasks panel's quiet look, and its answer.
 */
export function SubagentRow({
  id,
  call,
  steps,
}: {
  id: string;
  call: ToolChild;
  steps: readonly SubagentStep[];
}) {
  const { t } = useTranslation();
  const host = useHost();
  const openWebLink = useOpenWebLink();
  const [isOpen, setIsOpen] = useState(false);
  const head = useId();
  const panel = useId();
  const purpose = field(call.input, 'description') ?? field(call.input, 'subagent_type');
  const title = purpose
    ? t('crewLive.subagent.title', { title: purpose })
    : t('crewLive.subagent.untitled');
  const prompt = field(call.input, 'prompt');
  const model = modelOf(call.input);
  const shown = steps.filter((step) => step.kind !== 'call' || !isQuietTool(step.call.tool));
  const calls = shown.filter((step) => step.kind === 'call').length;
  const isRunning = call.state === 'running';
  const markdown = (text: string) => (
    <Markdown
      text={text}
      onLink={(url) => openWebLink(url)}
      onCopy={(copied) => void host.copyText(copied)}
    />
  );
  return (
    <div className={styles.callRow} data-item-id={id}>
      <RowHead
        id={head}
        icon={
          isRunning ? <DotsSpinner isSmall label={t('chat.toolRunning')} /> : <Bot {...ICON_SM} />
        }
        title={title}
        meta={
          <>
            {model && <span title={t('crew.runs.labelNoEffort', { model })}>{model}</span>}
            <span>{t('crewLive.subagent.steps', { count: calls })}</span>
            <CallMeta item={call} stats={null} isReasonShown />
          </>
        }
        isOpen={isOpen}
        controls={panel}
        onToggle={() => setIsOpen((open) => !open)}
      />
      {isOpen && (
        <div id={panel} className={styles.panel}>
          {prompt && (
            <div className={styles.section}>
              <p className={styles.sectionLabel}>{t('crewLive.subagent.prompt')}</p>
              <pre className={styles.quote}>{prompt}</pre>
            </div>
          )}
          {shown.length > 0 && (
            <div className={styles.steps}>
              {shown.map((step) => {
                if (step.kind === 'call') {
                  return (
                    <ToolRow
                      key={step.call.id}
                      item={step.call}
                      title={toolTitle(step.call, step.call.state === 'running', t)}
                      isCompact
                    />
                  );
                }
                if (step.kind === 'thinking') {
                  return <ThinkingRow key={step.id} text={step.text} />;
                }
                return (
                  <div key={step.id} className={styles.said}>
                    {markdown(step.text)}
                  </div>
                );
              })}
            </div>
          )}
          {call.state === 'done' && call.output.trim() !== '' && (
            <div className={styles.section}>
              <p className={styles.sectionLabel}>{t('crewLive.subagent.result')}</p>
              <div className={styles.said}>{markdown(call.output)}</div>
            </div>
          )}
          {shown.length === 0 && !prompt && call.state !== 'done' && (
            <p className={styles.quiet}>
              {isRunning ? t('crewLive.subagent.starting') : t('crewLive.subagent.nothing')}
            </p>
          )}
        </div>
      )}
    </div>
  );
}
