import { useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useSshServerMutation } from '@/ipc/mutations';
import { useInstances, useSshServers } from '@/ipc/queries';
import type {
  ApiError,
  InstanceId,
  SshAuthInput,
  SshRoute,
  SshServer,
  SshTestResult,
} from '@/ipc/types';
import { isValidPort, normalizeHost } from '@/lib/validation';
import { nameFromHost, parseSshCommand } from './parseSshCommand';
import {
  DEFAULT_SSH_PORT,
  isValidSshName,
  isValidSshUser,
  MAX_NOTE_CHARS,
  pendingHostKey,
  sameAccounts,
} from './sshServer';
import { failedResult } from './useSshTests';

export type AuthChoice = 'generate' | 'key' | 'password';
export type RouteChoice = SshRoute['kind'];

export interface SshDraftErrors {
  name?: string;
  host?: string;
  port?: string;
  user?: string;
  note?: string;
  password?: string;
  key?: string;
  passphrase?: string;
  jump?: string;
  proxy?: string;
  general?: ApiError;
}

export interface SaveOutcome {
  /** A generated key no one installed: the person adds the public key themselves. */
  showPublicKey: boolean;
  /** The public key was added to the server with the password just given. */
  installed: boolean;
}

function authChoiceOf(server: SshServer | undefined): AuthChoice {
  if (!server) return 'generate';
  if (server.auth.kind === 'password') return 'password';
  return server.auth.origin === 'generated' ? 'generate' : 'key';
}

/**
 * Form state for adding or editing an SSH server. Secrets are only ever sent: editing keeps the
 * stored one until something new is typed. A host key is trusted only after the person saw its
 * fingerprint, and nothing signs in before that.
 */
export function useSshServerDraft(
  existing: SshServer | undefined,
  onSaved: (server: SshServer, outcome: SaveOutcome) => void,
) {
  const { t } = useTranslation();
  const client = useDaemon();
  const host = useHost();
  const { data: servers } = useSshServers();
  const { data: instances } = useInstances();
  const editing = existing !== undefined;

  const [name, setName] = useState(existing?.name ?? '');
  const [address, setAddress] = useState(existing?.host ?? '');
  const [port, setPort] = useState<number>(existing?.port ?? DEFAULT_SSH_PORT);
  const [user, setUser] = useState(existing?.user ?? '');
  const [note, setNote] = useState(existing?.note ?? '');
  const [authChoice, setAuthChoice] = useState<AuthChoice>(authChoiceOf(existing));
  const [installPassword, setInstallPassword] = useState('');
  const [keyFile, setKeyFile] = useState<string | null>(null);
  const [keyText, setKeyText] = useState('');
  const [passphrase, setPassphrase] = useState('');
  const [password, setPassword] = useState('');
  const [routeChoice, setRouteChoice] = useState<RouteChoice>(existing?.route.kind ?? 'direct');
  const [jumpVia, setJumpVia] = useState<string | null>(
    existing?.route.kind === 'jump' ? existing.route.via : null,
  );
  const [proxyId, setProxyId] = useState<string | null>(
    existing?.route.kind === 'proxy' ? existing.route.proxy : null,
  );
  const [accounts, setAccounts] = useState<InstanceId[]>(existing?.accounts ?? []);
  const [submitted, setSubmitted] = useState(false);
  const [serverError, setServerError] = useState<ApiError | null>(null);
  const [testResult, setTestResult] = useState<SshTestResult | null>(null);
  const [isTesting, setTesting] = useState(false);
  const [isWorking, setWorking] = useState(false);
  // The host key the person trusted, for the address it was shown at.
  const [accepted, setAccepted] = useState<{ key: string; at: string } | null>(null);
  // Saving signs in (a generated key installed with a password): it waits for the trust card.
  const [savePending, setSavePending] = useState(false);
  // The card stays while the trusted key signs in, so the form doesn't jump under the pointer.
  const [isTrusting, setTrusting] = useState(false);
  const generation = useRef(0);

  const trimmedHost = address.trim();
  const at = `${normalizeHost(trimmedHost) ?? trimmedHost}:${port}`;
  const acceptedKey = accepted?.at === at ? accepted.key : null;

  const keepsGenerated =
    existing?.auth.kind === 'key' &&
    existing.auth.origin === 'generated' &&
    authChoice === 'generate';
  const keepsKey =
    existing?.auth.kind === 'key' &&
    existing.auth.origin === 'imported' &&
    authChoice === 'key' &&
    !keyFile &&
    !keyText.trim();
  const keepsPassword =
    existing?.auth.kind === 'password' && authChoice === 'password' && !password;

  const route: SshRoute | null =
    routeChoice === 'direct'
      ? { kind: 'direct' }
      : routeChoice === 'jump'
        ? jumpVia
          ? { kind: 'jump', via: jumpVia }
          : null
        : proxyId
          ? { kind: 'proxy', proxy: proxyId }
          : null;

  /** What saving sends as the secret; null when the chosen way still lacks one. */
  const authForSave = (): SshAuthInput | null => {
    switch (authChoice) {
      case 'generate':
        return keepsGenerated
          ? { kind: 'keep' }
          : { kind: 'generate', installPassword: installPassword || null };
      case 'key':
        if (keyFile) return { kind: 'keyFile', path: keyFile, passphrase: passphrase || null };
        if (keyText.trim()) {
          return { kind: 'key', privateKey: keyText.trim(), passphrase: passphrase || null };
        }
        return keepsKey ? { kind: 'keep' } : null;
      case 'password':
        if (password) return { kind: 'password', password };
        return keepsPassword ? { kind: 'keep' } : null;
    }
  };

  /** A test signs in the way saving will: a key to install is tried with its password. */
  const authForTest = (): SshAuthInput | null => {
    if (authChoice === 'generate' && installPassword) {
      return { kind: 'password', password: installPassword };
    }
    return authForSave();
  };

  /** Saving signs in to add the generated key, so the host key must be trusted first. */
  const signsInOnSave = authChoice === 'generate' && installPassword.length > 0;

  const errors = useMemo<SshDraftErrors>(() => {
    const result: SshDraftErrors = {};
    const trimmed = name.trim();
    if (submitted && !isValidSshName(trimmed)) result.name = t('sshServers.editor.errors.name');
    else if (
      trimmed &&
      servers?.some(
        (server) =>
          server.id !== existing?.id && server.name.toLowerCase() === trimmed.toLowerCase(),
      )
    ) {
      result.name = t('sshServers.editor.errors.nameTaken', { name: trimmed });
    }
    if (submitted && !normalizeHost(address)) result.host = t('sshServers.editor.errors.host');
    if (!isValidPort(port)) result.port = t('sshServers.editor.errors.port');
    if (submitted && !isValidSshUser(user.trim())) result.user = t('sshServers.editor.errors.user');
    if ([...note].length > MAX_NOTE_CHARS) result.note = t('sshServers.editor.errors.note');
    if (submitted) {
      if (authChoice === 'password' && !password && !keepsPassword) {
        result.password = t('sshServers.editor.errors.password');
      }
      if (authChoice === 'key' && !keyFile && !keyText.trim() && !keepsKey) {
        result.key = t('sshServers.editor.errors.key');
      }
      if (routeChoice === 'jump' && !jumpVia) result.jump = t('sshServers.editor.errors.jump');
      if (routeChoice === 'proxy' && !proxyId) result.proxy = t('sshServers.editor.errors.proxy');
    }
    if (serverError) {
      switch (serverError.code) {
        case 'invalid_name':
        case 'ssh_server_name_invalid':
          result.name ??= t('sshServers.editor.errors.name');
          break;
        case 'name_taken':
          result.name ??= t('sshServers.editor.errors.nameTaken', { name: trimmed });
          break;
        case 'invalid_host':
          result.host ??= t('sshServers.editor.errors.host');
          break;
        case 'invalid_port':
          result.port ??= t('sshServers.editor.errors.port');
          break;
        case 'ssh_key_passphrase_required':
          if (authChoice === 'key') {
            result.passphrase ??= describeError(serverError, currentLanguage()).title;
            break;
          }
          result.general = serverError;
          break;
        default:
          result.general = serverError;
      }
    }
    return result;
  }, [
    name,
    address,
    port,
    user,
    note,
    authChoice,
    password,
    keepsPassword,
    keyFile,
    keyText,
    keepsKey,
    routeChoice,
    jumpVia,
    proxyId,
    submitted,
    serverError,
    servers,
    existing,
    t,
  ]);

  const addressValid = normalizeHost(address) !== null && isValidPort(port);
  const isValid = () =>
    isValidSshName(name.trim()) &&
    addressValid &&
    isValidSshUser(user.trim()) &&
    [...note].length <= MAX_NOTE_CHARS &&
    authForSave() !== null &&
    route !== null &&
    !errors.name;

  const touch = () => {
    setServerError(null);
    setTestResult(null);
    setSavePending(false);
  };

  const add = useSshServerMutation('sshServer.add');
  const update = useSshServerMutation('sshServer.update');
  const setAccess = useSshServerMutation('sshServer.setAccess');
  const installKey = useSshServerMutation('sshServer.installKey');

  const ordered = (ids: readonly InstanceId[]) => {
    const wanted = new Set(ids);
    return (instances ?? []).map((view) => view.instance.id).filter((id) => wanted.has(id));
  };

  /** Runs a test of the settings on screen; the result replaces the last one. */
  const runTest = async (acceptHostKey: string | null): Promise<SshTestResult | null> => {
    const auth = authForTest();
    if (!auth || !route || !addressValid || !isValidSshUser(user.trim())) return null;
    const ticket = ++generation.current;
    setTesting(true);
    let result: SshTestResult;
    try {
      result = await client.call('sshServer.test', {
        server: null,
        draft: {
          base: existing?.id ?? null,
          host: trimmedHost,
          port,
          user: user.trim(),
          auth,
          route,
        },
        acceptHostKey,
      });
    } catch (error) {
      result = failedResult(error);
    }
    if (ticket !== generation.current) return null;
    setTesting(false);
    setTestResult(result);
    return result;
  };

  const persist = async (hostKey: string | null) => {
    const auth = authForSave();
    if (!auth || !route) return;
    setWorking(true);
    setServerError(null);
    const fields = {
      name: name.trim(),
      host: trimmedHost,
      port,
      user: user.trim(),
      auth,
      route,
      hostKey,
      note: note.trim(),
    };
    try {
      if (!existing) {
        const server = await add.mutateAsync({ ...fields, accounts: ordered(accounts) });
        onSaved(server, {
          showPublicKey: authChoice === 'generate' && !installPassword,
          installed: authChoice === 'generate' && installPassword.length > 0,
        });
        return;
      }
      let server = await update.mutateAsync({ ...fields, server: existing.id });
      if (!sameAccounts(accounts, existing.accounts)) {
        server = await setAccess.mutateAsync({ server: existing.id, accounts: ordered(accounts) });
      }
      let installed = false;
      if (keepsGenerated && installPassword) {
        server = await installKey.mutateAsync({ server: existing.id, password: installPassword });
        installed = true;
      }
      onSaved(server, { showPublicKey: false, installed });
    } catch (failure) {
      const apiError = toApiError(failure);
      if (apiError.code === 'ssh_host_key_unknown' || apiError.code === 'ssh_host_key_changed') {
        // The server needs to be recognized first: show its key, then save once trusted.
        setSavePending(true);
        await runTest(null);
      } else {
        setServerError(apiError);
      }
    } finally {
      setWorking(false);
    }
  };

  const keepsTrustedKey =
    existing?.hostKey != null && normalizeHost(address) === existing.host && port === existing.port;

  const save = async () => {
    setSubmitted(true);
    if (!isValid()) return;
    const needsTrust = signsInOnSave && !acceptedKey && !keepsTrustedKey;
    if (needsTrust) {
      setSavePending(true);
      const result = await runTest(null);
      if (!result) return;
      if (!result.isOk) return;
      setSavePending(false);
    }
    await persist(acceptedKey);
  };

  const pending = isTrusting
    ? (testResult?.hostKey ?? null)
    : pendingHostKey(testResult, acceptedKey);

  return {
    editing,
    existing,
    values: {
      name,
      host: address,
      port,
      user,
      note,
      authChoice,
      installPassword,
      keyFile,
      keyText,
      passphrase,
      password,
      routeChoice,
      jumpVia,
      proxyId,
      accounts,
    },
    errors,
    testResult,
    /** The host key the person still has to decide on. */
    pendingHostKey: pending,
    acceptedKey,
    keepsGenerated,
    keepsKey,
    keepsPassword,
    /** Saving waits for the host key question: the card says why. */
    savePending: savePending && pending !== null,
    isTrusting,
    isTesting,
    isSaving: isWorking,
    canTest:
      addressValid && isValidSshUser(user.trim()) && route !== null && authForTest() !== null,
    /** Anything typed that saving would keep: clicking outside the sheet must not lose it. */
    isDirty: existing
      ? name !== existing.name ||
        address !== existing.host ||
        port !== existing.port ||
        user !== existing.user ||
        note !== existing.note ||
        authChoice !== authChoiceOf(existing) ||
        Boolean(installPassword || keyFile || keyText || password) ||
        routeChoice !== existing.route.kind ||
        !sameAccounts(accounts, existing.accounts)
      : Boolean(name.trim() || address.trim() || user.trim() || note.trim()),
    setName: (value: string) => {
      setName(value);
      setServerError(null);
    },
    setHost: (value: string) => {
      setAddress(value);
      touch();
    },
    setPort: (value: number) => {
      setPort(value);
      touch();
    },
    setUser: (value: string) => {
      setUser(value);
      touch();
    },
    setNote: (value: string) => setNote(value),
    setAuthChoice: (value: AuthChoice) => {
      setAuthChoice(value);
      touch();
    },
    setInstallPassword: (value: string) => {
      setInstallPassword(value);
      touch();
    },
    setKeyText: (value: string) => {
      setKeyText(value);
      if (value) setKeyFile(null);
      touch();
    },
    setPassphrase: (value: string) => {
      setPassphrase(value);
      touch();
    },
    setPassword: (value: string) => {
      setPassword(value);
      touch();
    },
    clearKeyFile: () => {
      setKeyFile(null);
      touch();
    },
    chooseKeyFile: async () => {
      const path = await host.pickSshKey();
      if (!path) return;
      setKeyFile(path);
      setKeyText('');
      touch();
    },
    setRouteChoice: (value: RouteChoice) => {
      setRouteChoice(value);
      touch();
    },
    setJumpVia: (value: string) => {
      setJumpVia(value);
      touch();
    },
    setProxyId: (value: string) => {
      setProxyId(value);
      touch();
    },
    setAccounts: (value: InstanceId[]) => setAccounts(ordered(value)),
    /** Fills the fields from a pasted `ssh` command; false when the text names no server. */
    applyPaste: (text: string): boolean => {
      const parsed = parseSshCommand(text);
      if (!parsed) return false;
      setAddress(parsed.host);
      setPort(parsed.port ?? DEFAULT_SSH_PORT);
      if (parsed.user) setUser(parsed.user);
      if (!name.trim()) setName(nameFromHost(parsed.host));
      touch();
      return true;
    },
    test: () => {
      setSubmitted(true);
      setServerError(null);
      setSavePending(false);
      void runTest(acceptedKey);
    },
    /** Trusts the key the card shows and signs in with it; a waiting save continues. */
    trust: async () => {
      const shown = testResult?.hostKey;
      if (!shown) return;
      setAccepted({ key: shown.key, at });
      setTrusting(true);
      const result = await runTest(shown.key);
      setTrusting(false);
      if (result?.isOk && savePending) {
        setSavePending(false);
        await persist(shown.key);
      }
    },
    cancelTrust: () => {
      generation.current += 1;
      setTesting(false);
      setTrusting(false);
      setTestResult(null);
      setSavePending(false);
    },
    save: () => void save(),
  };
}

export type SshServerDraft = ReturnType<typeof useSshServerDraft>;
