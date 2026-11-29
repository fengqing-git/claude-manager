import { useQueryClient } from '@tanstack/react-query';
import type { TFunction } from 'i18next';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { toApiError } from '@/ipc/errors';
import { useAddMcpServer } from '@/ipc/mutations';
import { useMcpServers } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { ApiError, McpServer, NewMcpTransport } from '@/ipc/types';
import { splitArguments, type TransportKind, vmSource } from './mcpServer';

export interface KeyValueRow {
  id: string;
  key: string;
  value: string;
}

export interface RowErrors {
  key?: string;
  value?: string;
}

export interface McpDraftErrors {
  name?: string;
  command?: string;
  args?: string;
  url?: string;
  /** By row id, for the rows of the chosen type. */
  rows: Record<string, RowErrors>;
}

interface Values {
  name: string;
  kind: TransportKind;
  command: string;
  argsText: string;
  url: string;
  env: KeyValueRow[];
  headers: KeyValueRow[];
}

/** The names Claude Code accepts for a server. */
const SERVER_NAME = /^[A-Za-z0-9_-]{1,64}$/;
const ENV_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;
/** An HTTP token (RFC 9110), which is what a header name may be. */
const HEADER_NAME = /^[!#$%&'*+.^_`|~0-9A-Za-z-]+$/;

let rowCount = 0;
export function newRow(): KeyValueRow {
  rowCount += 1;
  return { id: `row-${rowCount}`, key: '', value: '' };
}

function isHttpUrl(text: string): boolean {
  try {
    const url = new URL(text.trim());
    return (url.protocol === 'http:' || url.protocol === 'https:') && url.hostname !== '';
  } catch {
    return false;
  }
}

const isBlank = (row: KeyValueRow) => row.key.trim() === '' && row.value === '';

function rowsOf(values: Values): KeyValueRow[] {
  return values.kind === 'stdio' ? values.env : values.headers;
}

/** A taken name shows while typing; everything else once the person tried to add. */
function validate(
  values: Values,
  takenNames: readonly string[],
  submitted: boolean,
  t: TFunction,
): McpDraftErrors {
  const errors: McpDraftErrors = { rows: {} };
  const name = values.name.trim();
  if (takenNames.includes(name)) errors.name = t('mcp.sheet.errors.nameTaken', { name });
  if (!submitted) return errors;
  if (!errors.name && !SERVER_NAME.test(name)) errors.name = t('mcp.sheet.errors.name');
  if (values.kind === 'stdio') {
    if (!values.command.trim()) errors.command = t('mcp.sheet.errors.command');
    if (splitArguments(values.argsText) === null) errors.args = t('mcp.sheet.errors.args');
  } else if (!isHttpUrl(values.url)) {
    errors.url = t('mcp.sheet.errors.url');
  }
  const isEnv = values.kind === 'stdio';
  const seen = new Set<string>();
  for (const row of rowsOf(values)) {
    if (isBlank(row)) continue;
    const key = row.key.trim();
    // Header names ignore case; environment variable names don't.
    const comparable = isEnv ? key : key.toLowerCase();
    const found: RowErrors = {};
    if (!key) found.key = t('mcp.sheet.errors.missingName');
    else if (!(isEnv ? ENV_NAME : HEADER_NAME).test(key)) {
      found.key = t(isEnv ? 'mcp.sheet.errors.envName' : 'mcp.sheet.errors.headerName');
    } else if (seen.has(comparable)) found.key = t('mcp.sheet.errors.duplicate');
    seen.add(comparable);
    if (!isEnv && /[\r\n]/.test(row.value)) found.value = t('mcp.sheet.errors.value');
    if (found.key || found.value) errors.rows[row.id] = found;
  }
  return errors;
}

function hasErrors(errors: McpDraftErrors): boolean {
  return Boolean(
    errors.name ||
      errors.command ||
      errors.args ||
      errors.url ||
      Object.keys(errors.rows).length > 0,
  );
}

function transportOf(values: Values): NewMcpTransport {
  const entries = Object.fromEntries(
    rowsOf(values)
      .filter((row) => !isBlank(row))
      .map((row) => [row.key.trim(), row.value]),
  );
  if (values.kind === 'stdio') {
    const args = splitArguments(values.argsText) ?? [];
    return { stdio: { command: values.command.trim(), args, env: entries } };
  }
  const target = { url: values.url.trim(), headers: entries };
  return values.kind === 'http' ? { http: target } : { sse: target };
}

/**
 * Form state for adding a server. Secret values live only here and in the request: nothing
 * shows them again once the server is added.
 */
export function useMcpDraft(onAdded: (server: McpServer) => void) {
  const { t } = useTranslation();
  const queries = useQueryClient();
  const { data } = useMcpServers();
  const [values, setValues] = useState<Values>({
    name: '',
    kind: 'stdio',
    command: '',
    argsText: '',
    url: '',
    env: [],
    headers: [],
  });
  const [submitted, setSubmitted] = useState(false);
  const [serverError, setServerError] = useState<ApiError | null>(null);
  const takenNames =
    data?.servers.filter((server) => !vmSource(server)).map((server) => server.name) ?? [];
  const errors = validate(values, takenNames, submitted, t);

  const add = useAddMcpServer({
    onSuccess: onAdded,
    onError: (error) => {
      setServerError(toApiError(error));
      // The name may have just been set up in Claude Code; the list will say so at the field.
      void queries.invalidateQueries({ queryKey: queryKeys.mcp });
    },
  });

  const set =
    <K extends keyof Values>(key: K) =>
    (value: Values[K]) => {
      setValues((current) => ({ ...current, [key]: value }));
      setServerError(null);
    };

  return {
    values,
    errors,
    /** A refusal that isn't about one field; a name in use shows at the name instead. */
    generalError:
      serverError && !(serverError.code === 'invalid_request' && errors.name) ? serverError : null,
    isAdding: add.isPending,
    /** Whether anything was typed, so a stray click outside doesn't throw it away. */
    isDirty:
      values.name !== '' ||
      values.command !== '' ||
      values.argsText !== '' ||
      values.url !== '' ||
      values.env.some((row) => !isBlank(row)) ||
      values.headers.some((row) => !isBlank(row)),
    setName: set('name'),
    setKind: set('kind'),
    setCommand: set('command'),
    setArgsText: set('argsText'),
    setUrl: set('url'),
    setEnv: set('env'),
    setHeaders: set('headers'),
    /** Sends the server, or returns false when a field needs fixing first. */
    save: (): boolean => {
      setSubmitted(true);
      setServerError(null);
      if (hasErrors(validate(values, takenNames, true, t))) return false;
      add.mutate({ name: values.name.trim(), transport: transportOf(values) });
      return true;
    },
  };
}

export type McpDraft = ReturnType<typeof useMcpDraft>;
