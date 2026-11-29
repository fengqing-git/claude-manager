import { EyeOff } from 'lucide-react';
import { useId, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { Collapse } from '@/lib/motion/Collapse';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { fieldStyles } from '@/ui/FieldParts';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { TextField } from '@/ui/TextField';
import { showToast } from '@/ui/Toast';
import styles from './AddMcpServerSheet.module.css';
import { KeyValueRows } from './KeyValueRows';
import { routeOfUrl, type TransportKind } from './mcpServer';
import { useMcpDraft } from './useMcpDraft';

const KINDS = [
  { id: 'stdio', label: 'stdio' },
  { id: 'http', label: 'HTTP' },
  { id: 'sse', label: 'SSE' },
] as const satisfies readonly { id: TransportKind; label: string }[];

/** Adds a server in Claude Manager: a command run on this computer, or an address. */
export function AddMcpServerSheet(props: ModalProps) {
  const { t } = useTranslation();
  const windows = isWindows();
  const typeLabel = useId();
  const typeHint = useId();
  const draft = useMcpDraft((server) => {
    props.onOpenChange(false);
    showToast({ title: t('mcp.sheet.added', { name: server.name }), tone: 'success' });
  });
  const { values, errors } = draft;
  const isCommand = values.kind === 'stdio';
  // Says what will really happen to the URL typed so far, as the daemon will route it.
  const route = isCommand ? null : routeOfUrl(values.url);
  const note = isCommand
    ? t(windows ? 'mcp.sheet.windows.stdioDescription' : 'mcp.sheet.stdioDescription')
    : route === 'forwarded'
      ? t(windows ? 'mcp.sheet.windows.forwardedDescription' : 'mcp.sheet.forwardedDescription')
      : route === 'direct'
        ? t('mcp.sheet.directDescription')
        : t(windows ? 'mcp.sheet.windows.urlDescription' : 'mcp.sheet.urlDescription');
  const form = useRef<HTMLFormElement>(null);

  // Lands on the first field to fix, so its message is read out.
  const submit = () => {
    if (draft.save()) return;
    requestAnimationFrame(() =>
      form.current?.querySelector<HTMLElement>('input[aria-invalid="true"]')?.focus(),
    );
  };

  return (
    <Sheet
      {...props}
      title={t('mcp.sheet.title')}
      isDismissable={!draft.isDirty}
      footer={(close) => (
        <>
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button variant="primary" isPending={draft.isAdding} onPress={submit}>
            {t('mcp.sheet.add')}
          </Button>
        </>
      )}
    >
      <form
        ref={form}
        className={styles.form}
        // The draft explains every problem in place; the browser's own bubbles would not.
        noValidate
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        {draft.generalError && <ErrorNotice error={draft.generalError} />}
        <TextField
          label={t('mcp.sheet.name')}
          placeholder={t('mcp.sheet.namePlaceholder')}
          value={values.name}
          onChange={draft.setName}
          errorMessage={errors.name}
          autoFocus
          autoComplete="off"
          spellCheck="false"
          isRequired
        />

        <div className={styles.type}>
          <span id={typeLabel} className={fieldStyles.label}>
            {t('mcp.sheet.type')}
          </span>
          <SegmentedControl<TransportKind>
            aria-labelledby={typeLabel}
            aria-describedby={typeHint}
            segments={KINDS}
            value={values.kind}
            onChange={draft.setKind}
          />
          <p id={typeHint} className={fieldStyles.description}>
            {note}
          </p>
        </div>

        <Collapse isOpen={isCommand} gap="16px">
          <div className={styles.command}>
            <TextField
              label={t('mcp.sheet.command')}
              placeholder="npx"
              value={values.command}
              onChange={draft.setCommand}
              errorMessage={errors.command}
              isMono
              autoComplete="off"
              spellCheck="false"
              isRequired
            />
            <TextField
              label={t('mcp.sheet.args')}
              description={t('mcp.sheet.argsDescription')}
              placeholder="-y chrome-devtools-mcp@latest"
              value={values.argsText}
              onChange={draft.setArgsText}
              errorMessage={errors.args}
              isMono
              autoComplete="off"
              spellCheck="false"
            />
          </div>
        </Collapse>
        <Collapse isOpen={!isCommand} gap="16px">
          <TextField
            label={t('mcp.sheet.url')}
            aria-describedby={typeHint}
            placeholder="https://mcp.example.com/mcp"
            value={values.url}
            onChange={draft.setUrl}
            errorMessage={errors.url}
            isMono
            autoComplete="off"
            spellCheck="false"
            isRequired
          />
        </Collapse>

        {isCommand ? (
          <KeyValueRows
            key="env"
            legend={t('mcp.sheet.env')}
            rows={values.env}
            onChange={draft.setEnv}
            errors={errors.rows}
            addLabel={t('mcp.sheet.envAdd')}
            keyPlaceholder="API_KEY"
            columns={{ key: t('mcp.sheet.keyColumn'), value: t('mcp.sheet.valueColumn') }}
            labels={(index) => ({
              key: t('mcp.sheet.envNameLabel', { index }),
              value: t('mcp.sheet.envValueLabel', { index }),
              remove: t('mcp.sheet.envRemove', { index }),
            })}
          />
        ) : (
          <KeyValueRows
            key="headers"
            legend={t('mcp.sheet.headers')}
            rows={values.headers}
            onChange={draft.setHeaders}
            errors={errors.rows}
            addLabel={t('mcp.sheet.headerAdd')}
            keyPlaceholder="Authorization"
            columns={{ key: t('mcp.sheet.keyColumn'), value: t('mcp.sheet.valueColumn') }}
            labels={(index) => ({
              key: t('mcp.sheet.headerNameLabel', { index }),
              value: t('mcp.sheet.headerValueLabel', { index }),
              remove: t('mcp.sheet.headerRemove', { index }),
            })}
          />
        )}

        <p className={styles.secrets}>
          <EyeOff aria-hidden="true" />
          <span>{t('mcp.sheet.secretsNote')}</span>
        </p>
        <button type="submit" hidden />
      </form>
    </Sheet>
  );
}
