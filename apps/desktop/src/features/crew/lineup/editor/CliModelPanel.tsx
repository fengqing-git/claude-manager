import { Check, ChevronLeft, RefreshCw, Search, X } from 'lucide-react';
import { useState } from 'react';
import {
  Autocomplete,
  Button,
  Input,
  type Key,
  ListBox,
  ListBoxItem,
  SearchField,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { AgentCli, AgentModel, HostAgent } from '@/ipc/types';
import { IconButton } from '@/ui/IconButton';
import { findModels, isCliModel } from '../../model/cliModel';
import styles from './CliModelPanel.module.css';

// No model is called so: an id begins with a letter or digit.
const DEFAULT = ':default';
const TYPED = ':typed';
/** With more than these the list keeps its height, so nothing moves while it narrows. */
const SHORT_LIST = 8;

function ModelRow({ id, name, detail }: { id: string; name: string; detail?: string }) {
  return (
    <ListBoxItem id={id} textValue={name} className={styles.item}>
      {({ isSelected }) => (
        <>
          <span className={styles.text}>
            <span className={styles.name}>{name}</span>
            {detail && <span className={styles.detail}>{detail}</span>}
          </span>
          <span className={styles.check}>{isSelected && <Check aria-hidden="true" />}</span>
        </>
      )}
    </ListBoxItem>
  );
}

/**
 * The model of a card done by an agent CLI from the catalog: one field that searches what the CLI
 * lists and takes any other name it knows. Return picks the first row, which is the listed model
 * found, or else the name as typed.
 */
export function CliModelPanel({
  agent,
  cli,
  model,
  models,
  state,
  problem,
  isRefreshing,
  onRefresh,
  onPick,
  onBack,
}: {
  agent: HostAgent;
  cli: AgentCli;
  /** The card's own; absent for the agent's. */
  model: string | undefined;
  /** What the CLI lists; empty when it cannot list any, or has not yet. */
  models: readonly AgentModel[];
  state: 'ready' | 'loading' | 'unreadable';
  /** Why the list could not be read, in the daemon's words. */
  problem: string | undefined;
  isRefreshing: boolean;
  onRefresh: () => void;
  onPick: (model: string | undefined) => void;
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const [text, setText] = useState('');
  const typed = text.trim();
  const { shown, more } = findModels(models, typed);
  const isTyping = typed !== '';
  const isListed = (id: string) => models.some((each) => each.id === id);
  // An earlier choice, or one given by its name, still shows as the one in use.
  const unlisted = model !== undefined && !isListed(model) ? model : undefined;
  const isNew = isCliModel(typed) && !isListed(typed);
  const isEmpty = isTyping && shown.length === 0 && !isNew;
  const label = t(
    cli.listsModels ? 'crewLineup.editor.modelSearch' : 'crewLineup.editor.modelType',
  );

  const pick = (key: Key) => {
    onPick(key === DEFAULT ? undefined : key === TYPED ? typed : String(key));
  };

  const note = () => {
    if (isEmpty) {
      return isCliModel(typed.replace(/\s+/g, '')) && cli.listsModels
        ? t('crewLineup.editor.modelNone')
        : t('crewLineup.agent.modelInvalid');
    }
    if (more > 0) return t('crewLineup.agent.modelMore', { count: more });
    if (!cli.listsModels) return t('crewLineup.editor.modelNoList', { name: cli.name });
    if (state === 'loading') return t('crewLineup.editor.reading');
    if (state === 'unreadable') {
      return t('crewLineup.agent.optionsProblem', {
        problem: problem ?? t('crewLineup.agent.optionsFailed'),
      });
    }
    return null;
  };
  const about = note();

  return (
    <div className={styles.panel}>
      <header className={styles.head}>
        <Button className={styles.back} aria-label={t('crewLineup.editor.back')} onPress={onBack}>
          <ChevronLeft aria-hidden="true" />
        </Button>
        <h3 className={styles.title}>{t('crewLineup.editor.model')}</h3>
        {cli.listsModels && (
          <IconButton
            label={t('crewLineup.agent.refreshModels')}
            icon={<RefreshCw />}
            size="small"
            isPending={isRefreshing || state === 'loading'}
            onPress={onRefresh}
          />
        )}
      </header>
      <Autocomplete inputValue={text} onInputChange={setText}>
        <SearchField autoFocus aria-label={label} className={styles.search}>
          {cli.listsModels && <Search className={styles.icon} aria-hidden="true" />}
          <Input className={styles.input} placeholder={label} />
          {text !== '' && (
            <Button className={styles.clear} aria-label={t('crewLineup.editor.modelClear')}>
              <X aria-hidden="true" />
            </Button>
          )}
        </SearchField>
        <ListBox
          aria-label={t('crewLineup.editor.model')}
          className={styles.list}
          data-long={models.length > SHORT_LIST || undefined}
          selectionMode="single"
          escapeKeyBehavior="none"
          selectedKeys={[model ?? DEFAULT]}
          // Nothing left is the chosen one picked again, which stays.
          onSelectionChange={(keys) => {
            if (keys !== 'all') pick([...keys][0] ?? model ?? DEFAULT);
          }}
          renderEmptyState={() => <p className={styles.empty}>{about}</p>}
        >
          {!isTyping && (
            <ModelRow
              id={DEFAULT}
              name={t('crewLineup.editor.default')}
              detail={
                agent.model
                  ? t('crewLineup.editor.modelOwn', { model: agent.model })
                  : t('crewLineup.agent.effortDefaultHint')
              }
            />
          )}
          {!isTyping && unlisted && <ModelRow id={unlisted} name={unlisted} />}
          {shown.map(({ id, label: name }) => (
            <ModelRow key={id} id={id} name={name} detail={name === id ? undefined : id} />
          ))}
          {isNew && <ModelRow id={TYPED} name={t('crewLineup.editor.modelUse', { id: typed })} />}
        </ListBox>
      </Autocomplete>
      <p
        className={isEmpty ? 'visually-hidden' : styles.note}
        role="status"
        data-empty={about === null || undefined}
      >
        {about}
      </p>
    </div>
  );
}
