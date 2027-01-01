// The accounts' Antigravity in the preview: adding it, its installation, both ways to sign in,
// what can be wrong with it, and taking it out again.
import { keyProblem, readAddress } from '@/features/agyAccount/apiKey';
import { apiError, DaemonError } from '../../errors';
import type { MethodName } from '../../methods';
import type {
  ApiError,
  InstanceQuota,
  InstanceView,
  ProviderModels,
  ProviderRemoved,
  ProviderSetup,
  ProviderSignIn,
  ProviderSignInStep,
  ProviderStatus,
  ProviderTarget,
  RemoveProvider,
  SignInToProvider,
  StartChat,
} from '../../types';
import type { MockInstance } from '../fixtures';
import { fromUrl, hasFlag } from '../fromUrl';
import type { MockRuntime } from '../runtime';
import { CHROME_NOT_INSTALLED } from '../signIns';
import {
  AGY_ACCOUNT,
  AGY_CODE_WRONG,
  AGY_KEY_NOT_SAVED,
  AGY_NOT_DOWNLOADED,
  AGY_SIGN_IN_EXPIRED,
  AGY_SIGN_IN_REFUSED,
  AGY_SIGN_IN_SLOW,
  agyCase,
  agyError,
  KEY_REFUSED,
  MOCK_AGY,
  MOCK_AGY_CASES,
  MOCK_AGY_CHATS,
  MOCK_AGY_SET_ASIDE,
  MOCK_AGY_SIGN_IN_ENDS,
  MOCK_AGY_VERSION,
  type MockAgyCase,
  type MockAgySignInEnd,
  SUSPENDED,
} from './cases';
import { agyOffer } from './models';
import { agyQuotaAt } from './quota';

const INSTALL_STEPS = [3, 16, 39, 64, 88, 100];
const MOST_CHATS = 12;
const READY: ProviderSetup = { kind: 'ready' };
const OUT: ProviderSignIn = { kind: 'signedOut' };

type AnyHandler = (params: unknown) => unknown;
type Handlers = Partial<Record<MethodName, AnyHandler>>;

export interface AgyDeps {
  runtime: MockRuntime;
  /** Starts the account unless it runs; why it did not come up, or null once it has. */
  startAccount(instance: string): Promise<ApiError | null>;
}

const isRunning = (entry: MockInstance) => entry.status.state.kind === 'running';
const hasIt = ({ instance }: MockInstance) => instance.hasAntigravity === true;

export class MockAgy {
  private readonly runtime: MockRuntime;
  private next: MockAgySignInEnd = 'done';
  private failsInstall = false;
  private setAside: string | undefined;
  /** Counts what an account's Antigravity was told to do: what was called off goes no further. */
  private readonly rounds = new Map<string, number>();
  private readonly states = new Map<string, string>();
  /** The folders the person let it work in, each by its account. */
  private readonly trusted = new Set<string>();

  constructor(private readonly deps: AgyDeps) {
    this.runtime = deps.runtime;
    // `?agy=browserSignIn` puts account 2 in a case from the start, `?agyAuth=expired` has sign-ins
    // go that way, and `?agyAlone` leaves account 2 nothing but Antigravity. With `?agyTrusts` it
    // works in every folder without asking, with `?agyStrangeFiles` there are some to put aside.
    const first = fromUrl('agy', MOCK_AGY_CASES);
    this.next = fromUrl('agyAuth', MOCK_AGY_SIGN_IN_ENDS) ?? 'done';
    if (hasFlag('agyStrangeFiles')) this.hasStrangeFiles();
    if (first) this.runtime.schedule(0, () => this.play(2, first, hasFlag('agyAlone')));
    for (const { instance, status } of this.runtime.state.instances) {
      this.states.set(instance.id, status.state.kind);
    }
    this.runtime.subscribe((event) => {
      if (event.event !== 'instance.status') return;
      const { instance, status } = event.data;
      if (this.states.get(instance) === status.state.kind) return;
      this.states.set(instance, status.state.kind);
      const entry = this.runtime.state.instances.find((each) => each.instance.id === instance);
      if (entry && hasIt(entry)) this.follow(entry);
    });
  }

  /** Those of its own, and the shared ones, which `others` answer for the other agents. */
  handlers(others: Handlers): Handlers {
    const shared = (method: MethodName, mine: (params: never) => unknown): AnyHandler => {
      const theirs = others[method];
      return (params) =>
        (params as { provider?: string }).provider === MOCK_AGY
          ? mine(params as never)
          : theirs?.(params);
    };
    const quota = others['instance.quota'];
    const own: Partial<Record<string, AnyHandler>> = {
      'provider.signIn': (params) => this.signIn(params as SignInToProvider),
      'provider.openSignInPage': (params) => {
        const { id } = this.find(params as ProviderTarget).instance;
        this.runtime.showChrome(id);
        return this.runtime.browserStatus(id);
      },
      'provider.submitCode': (params) => this.submitCode(this.find(params as ProviderTarget)),
      'provider.cancelSignIn': (params) => {
        const entry = this.find(params as ProviderTarget);
        this.begin(entry);
        this.put(entry, { signingIn: undefined });
        return null;
      },
      'provider.signOut': (params) => {
        const entry = this.find(params as ProviderTarget);
        this.refuseStopped(entry);
        this.begin(entry);
        return this.put(entry, { signIn: OUT, signingIn: undefined, problem: undefined });
      },
      'provider.refresh': (params) => {
        const entry = this.find(params as ProviderTarget);
        this.refuseStopped(entry);
        const { setup, version, signIn } = this.statusOf(entry);
        if (setup.kind === 'failed' && version) return this.put(entry, { setup: READY });
        return signIn.kind === 'unread' ? this.put(entry, { signIn: OUT }) : this.statusOf(entry);
      },
      'provider.tryAgain': (params) =>
        this.put(this.find(params as ProviderTarget), { problem: undefined }),
      'provider.models': (params): ProviderModels => {
        const entry = this.find(params as ProviderTarget);
        const { setup, signIn } = this.statusOf(entry);
        const isRead =
          setup.kind === 'ready' && (signIn.kind === 'apiKey' || signIn.kind === 'account');
        const { models } = agyOffer(signIn);
        return {
          instance: entry.instance.id,
          provider: MOCK_AGY,
          models: isRead ? structuredClone([...models]) : [],
          ...(isRead && models[0]
            ? { defaultModel: models[0].id, readAt: this.runtime.timestamp() }
            : {}),
        };
      },
      'provider.setChatLimit': (params) => {
        const { limit } = params as { limit?: number | null };
        const entry = this.find(params as ProviderTarget);
        if (limit != null && (!Number.isInteger(limit) || limit < 1 || limit > MOST_CHATS)) {
          this.runtime.fail('invalid_request', `no such limit: ${limit}`, { field: 'limit' });
        }
        const chatLimit = { limit: limit ?? MOCK_AGY_CHATS, usual: MOCK_AGY_CHATS };
        return this.put(entry, { chatLimit });
      },
    };
    return {
      ...(own as Handlers),
      'instance.addProvider': shared('instance.addProvider', ({ instance }: { instance: string }) =>
        this.add(this.runtime.findInstance(instance)),
      ),
      'instance.removeProvider': shared('instance.removeProvider', (params: RemoveProvider) =>
        this.remove(params),
      ),
      ...(quota
        ? {
            'instance.quota': (params) => {
              const entry = this.runtime.findInstance((params as { instance: string }).instance);
              const read = quota(params) as InstanceQuota;
              const { signIn } = this.statusOf(entry);
              if (!hasIt(entry) || signIn.kind !== 'account') return read;
              return { ...read, providers: [agyQuotaAt(this.runtime.now(), signIn.plan)] };
            },
          }
        : {}),
    };
  }

  /** Asked once for a folder of an account, and never again once the person said yes. */
  folderRefusal({ instance, folder, trustsFolder }: StartChat): ApiError | null {
    const place = `${this.runtime.findInstance(instance).instance.id}:${folder}`;
    if (trustsFolder) this.trusted.add(place);
    if (this.trusted.has(place) || hasFlag('agyTrusts')) return null;
    return agyError('provider_folder_not_trusted', 'the folder is not trusted yet', { folder });
  }

  /** How many of its conversations run at once. */
  chatLimit(instance: string): number {
    return this.statusOf(this.runtime.findInstance(instance)).chatLimit?.limit ?? MOCK_AGY_CHATS;
  }

  /** Why a conversation with the account's Antigravity does not open now; null: it does. */
  chatRefusal(instance: string): ApiError | null {
    const { setup, signIn, problem } = this.statusOf(this.runtime.findInstance(instance));
    if (setup.kind === 'failed') return setup.error;
    if (setup.kind !== 'ready') return agyError('provider_not_installed', 'agy is not installed');
    if (problem?.kind === 'suspended') {
      const page = problem.appealPage;
      return agyError('provider_suspended', 'the account is suspended', {
        detail: problem.words,
        ...(page ? { page } : {}),
      });
    }
    if (problem?.kind === 'keyRefused') {
      const host = signIn.kind === 'apiKey' ? signIn.host : undefined;
      return agyError('provider_key_refused', 'the key was refused', {
        detail: problem.words,
        ...(host ? { host } : {}),
      });
    }
    if (problem?.kind === 'settingsBroken') {
      return agyError('provider_settings_broken', 'the settings file cannot be read', {
        file: problem.file,
        ...(problem.words ? { detail: problem.words } : {}),
      });
    }
    if (signIn.kind !== 'apiKey' && signIn.kind !== 'account') {
      return agyError('provider_signed_out', `the account's Antigravity is ${signIn.kind}`);
    }
    return null;
  }

  /** The account is stuck on what a turn failed for, until the person sees to it. */
  turnFailed(instance: string, { kind }: Record<string, string>): void {
    const entry = this.runtime.findInstance(instance);
    const status = this.statusOf(entry);
    const { signIn } = status;
    if (kind === 'key_refused') this.replace(entry, { ...status, problem: KEY_REFUSED });
    if (kind === 'suspended') this.replace(entry, { ...status, problem: SUSPENDED });
    if (kind !== 'signed_out') return;
    const email = signIn.kind === 'account' ? signIn.email : undefined;
    this.replace(entry, { ...status, signIn: { kind: 'ended', ...(email ? { email } : {}) } });
  }

  // ── Controls for development and tests ──

  play(slot: number, which: MockAgyCase, isAlone = false): void {
    const entry = this.runtime.state.instances.find((each) => each.instance.slot === slot);
    if (!entry) return;
    this.begin(entry);
    const status = agyCase(which, this.runtime.timestamp());
    this.has(entry, status !== null, isAlone);
    this.runtime.instanceChanged(entry);
    this.replace(entry, status);
  }

  /** How sign-ins go from now on. */
  signInEnds(end: MockAgySignInEnd): void {
    this.next = end;
  }

  failNextInstall(): void {
    this.failsInstall = true;
  }

  /** Files nobody knows are among its own when it is taken out. */
  hasStrangeFiles(): void {
    this.setAside = MOCK_AGY_SET_ASIDE;
  }

  // ── Adding, installing and taking out ──

  private add(entry: MockInstance): InstanceView {
    const failedBefore = this.statusOf(entry).setup.kind === 'failed';
    if (!hasIt(entry) || failedBefore) {
      this.has(entry, true);
      this.runtime.instanceChanged(entry);
      const fresh = agyCase('waiting', this.runtime.timestamp());
      this.replace(
        entry,
        failedBefore ? { ...this.statusOf(entry), setup: { kind: 'waiting' } } : fresh,
      );
      if (isRunning(entry)) this.install(entry);
    }
    return this.runtime.view(entry);
  }

  private async remove({ instance }: RemoveProvider): Promise<ProviderRemoved> {
    const entry = this.runtime.findInstance(instance);
    if (!hasIt(entry)) return this.runtime.view(entry);
    const { hasClaude = true, hasCodex = false } = entry.instance;
    if (!hasClaude && !hasCodex) {
      throw new DaemonError(
        apiError('invalid_request', 'antigravity stays: only_provider', {
          reason: 'only_provider',
        }),
      );
    }
    const failure = await this.deps.startAccount(entry.instance.id);
    if (failure) throw new DaemonError(failure);
    this.begin(entry);
    this.has(entry, false);
    this.runtime.instanceChanged(entry);
    this.replace(entry, null);
    const { setAside } = this;
    return { ...this.runtime.view(entry), ...(setAside ? { setAside } : {}) };
  }

  /** What waits for a start is installed once Linux runs; a stop calls off what was under way. */
  private follow(entry: MockInstance): void {
    const { setup, signingIn } = this.statusOf(entry);
    if (isRunning(entry)) {
      if (setup.kind === 'waiting') this.install(entry);
      return;
    }
    if (entry.status.state.kind === 'starting') return;
    if (setup.kind === 'installing') {
      this.begin(entry);
      this.put(entry, { setup: { kind: 'waiting' } });
    }
    if (signingIn && signingIn.step.kind !== 'failed') {
      this.begin(entry);
      this.put(entry, { signingIn: undefined });
    }
  }

  private install(entry: MockInstance): void {
    const round = this.begin(entry);
    const step = (index: number) => {
      if (!this.isCurrent(entry, round)) return;
      const percent = INSTALL_STEPS[index];
      if (percent === undefined) {
        const { signIn } = this.statusOf(entry);
        this.put(entry, {
          setup: READY,
          version: MOCK_AGY_VERSION,
          signIn: signIn.kind === 'unread' ? OUT : signIn,
        });
      } else if (index === 2 && this.failsInstall) {
        this.failsInstall = false;
        this.put(entry, { setup: { kind: 'failed', error: AGY_NOT_DOWNLOADED } });
      } else {
        this.put(entry, { setup: { kind: 'installing', percent } });
        this.later(900, () => step(index + 1));
      }
    };
    this.put(entry, { setup: { kind: 'installing' } });
    this.later(500, () => step(0));
  }

  // ── Signing in ──

  private async signIn({ way, ...target }: SignInToProvider): Promise<ProviderStatus> {
    const entry = this.find(target);
    if (way.kind === 'apiKey') return this.storeKey(entry, way.key, way.baseUrl ?? '');
    const kind = way.kind;
    const round = this.begin(entry);
    const startedAt = this.runtime.timestamp();
    const move = (step: ProviderSignInStep) => {
      if (this.isCurrent(entry, round)) {
        this.put(entry, { signingIn: { way: kind, step, startedAt } });
      }
    };
    const wait = () => {
      if (!this.isCurrent(entry, round)) return;
      move({ kind: 'waiting' });
      this.runtime.showChrome(entry.instance.id);
      if (this.next === 'waits') return;
      if (this.next === 'expired') {
        this.later(4500, () => move({ kind: 'failed', error: AGY_SIGN_IN_EXPIRED }));
      } else if (kind === 'browser') this.later(4500, () => this.finish(entry, round, move));
    };
    move({ kind: 'starting', isPreparingBrowser: false });
    void this.deps.startAccount(entry.instance.id).then((failure) => {
      if (failure) {
        move({ kind: 'failed', error: failure });
        return;
      }
      if (this.next !== 'installs' && this.next !== 'installFails') {
        this.later(900, wait);
        return;
      }
      move({ kind: 'starting', isPreparingBrowser: true });
      this.later(5000, () =>
        this.next === 'installFails'
          ? move({ kind: 'failed', error: CHROME_NOT_INSTALLED })
          : wait(),
      );
    });
    return this.statusOf(entry);
  }

  private finish(
    entry: MockInstance,
    round: number,
    move: (step: ProviderSignInStep) => void,
  ): void {
    if (this.next === 'refused') move({ kind: 'failed', error: AGY_SIGN_IN_REFUSED });
    else if (this.next === 'codeWrong') move({ kind: 'failed', error: AGY_CODE_WRONG });
    else if (this.next === 'slow') move({ kind: 'failed', error: AGY_SIGN_IN_SLOW });
    else if (this.isCurrent(entry, round)) {
      this.put(entry, { signIn: AGY_ACCOUNT, signingIn: undefined, problem: undefined });
    }
  }

  private submitCode(entry: MockInstance): ProviderStatus {
    const { signingIn } = this.statusOf(entry);
    if (signingIn?.way !== 'code' || signingIn.step.kind !== 'waiting') return this.statusOf(entry);
    const round = this.rounds.get(entry.instance.id) ?? 0;
    const move = (step: ProviderSignInStep) => {
      if (this.isCurrent(entry, round)) this.put(entry, { signingIn: { ...signingIn, step } });
    };
    move({ kind: 'checking' });
    this.later(1600, () => this.finish(entry, round, move));
    return this.statusOf(entry);
  }

  /** Checked as the background service does; the key itself is kept nowhere, not even here. */
  private async storeKey(
    entry: MockInstance,
    key: string,
    baseUrl: string,
  ): Promise<ProviderStatus> {
    if (keyProblem(key)) {
      this.runtime.fail('invalid_request', 'the key cannot be one', { field: 'key' });
    }
    const address = readAddress(baseUrl);
    if (address && 'problem' in address) {
      this.runtime.fail('invalid_request', 'the address cannot be used', { field: 'baseUrl' });
    }
    const failure = await this.deps.startAccount(entry.instance.id);
    if (failure) throw new DaemonError(failure);
    if (this.next === 'keyNotSaved') throw new DaemonError(AGY_KEY_NOT_SAVED);
    this.begin(entry);
    return this.put(entry, {
      signIn: { kind: 'apiKey', ...(address ? { host: address.host } : {}) },
      signingIn: undefined,
      problem: undefined,
    });
  }

  // ── Plumbing ──

  private has(entry: MockInstance, hasAntigravity: boolean, isAlone = false): void {
    const { hasClaude = true, hasCodex = false } = entry.instance;
    entry.instance = {
      ...entry.instance,
      hasClaude: hasClaude && !isAlone,
      hasCodex: hasCodex && !isAlone,
      hasAntigravity,
    };
  }

  private find({ instance }: ProviderTarget): MockInstance {
    const entry = this.runtime.findInstance(instance);
    if (!hasIt(entry)) {
      this.runtime.fail('provider_missing', 'the account does not have Antigravity', {
        provider: 'Antigravity',
      });
    }
    return entry;
  }

  private refuseStopped(entry: MockInstance): void {
    if (isRunning(entry)) return;
    this.runtime.fail('instance_not_running', 'the account is not running', {
      account: entry.instance.name,
    });
  }

  private statusOf(entry: MockInstance): ProviderStatus {
    const { providers } = entry.status;
    return structuredClone(
      providers?.[0] ?? {
        provider: MOCK_AGY,
        setup: { kind: 'waiting' },
        signIn: { kind: 'unread' },
      },
    );
  }

  private put(entry: MockInstance, patch: Partial<ProviderStatus>): ProviderStatus {
    return this.replace(entry, { ...this.statusOf(entry), ...patch }) as ProviderStatus;
  }

  private replace(entry: MockInstance, status: ProviderStatus | null): ProviderStatus | null {
    this.runtime.setStatus(entry, { providers: status ? [status] : undefined });
    return structuredClone(status);
  }

  /** Calls off what the account's Antigravity was doing, and starts afresh. */
  private begin(entry: MockInstance): number {
    const round = (this.rounds.get(entry.instance.id) ?? 0) + 1;
    this.rounds.set(entry.instance.id, round);
    return round;
  }

  private isCurrent(entry: MockInstance, round: number): boolean {
    return this.rounds.get(entry.instance.id) === round;
  }

  private later(milliseconds: number, task: () => void): void {
    this.runtime.schedule(this.runtime.options.live ? milliseconds : 20, task);
  }
}
