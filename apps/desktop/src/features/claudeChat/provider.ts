// Whose agent a conversation is with. What differs between the agents is answered here alone:
// every other file asks these functions and never compares the word itself.
import type { ChatProvider, Provider } from '@/ipc/types';

interface Traits {
  /** The brand's name, the same in every language. */
  name: string;
  /** What runs its conversations, where a sentence is about the program and not the agent. */
  program: string;
  /** What a script runs it with, nobody at it. */
  headlessCommand: string;
  /**
   * This computer's terminal opens it with a command of its own in each account, which begins so
   * and ends in the account's number: `claude2`. Null for one that has none.
   */
  command: string | null;
  /**
   * The conversation can also be shown, and typed in, as a terminal. One without goes on in its
   * own program in a tab beside the chat (`terminal/besideChat.ts`).
   */
  hasTerminal: boolean;
  /** What takes a conversation up in a terminal, with its session after it. */
  resumes: readonly string[];
  /** It names a new conversation itself: until then the daemon calls it by a stand-in. */
  namesConversations: boolean;
  /**
   * Its desktop app and its command line share an account: a conversation works with the sign-in
   * of either (docs/engines.md), and may be open over there.
   */
  hasDesktopApp: boolean;
  /** The effort a new conversation starts at; null leaves it to the model it starts on. */
  effort: string | null;
  /** What asks the daemon for the models it offers an account. */
  models: 'claude.models' | 'codex.models' | 'provider.models';
  /**
   * Another mode, model or effort can be picked at any time, and is what the next message goes
   * with: a turn that runs ends as it began. Else only between turns, and full access by starting
   * the agent again.
   */
  switchesWithNextMessage: boolean;
  /**
   * With nothing to do, the program of a conversation that is still open may make room for another
   * one's: the next message starts it again.
   */
  restsWhenIdle: boolean;
  /** Which permission modes there are is each conversation's to say; else always the same ones. */
  listsModes: boolean;
  /** A model picked is what its new conversations start on by itself; else this app sees to it. */
  keepsModel: boolean;
  /**
   * What is allowed from now on it keeps itself, for all its conversations in the account; else
   * a settings file does, which the option names.
   */
  keepsRules: boolean;
  /**
   * A yes can hold for the rest of the conversation, which the daemon sees to and the card says how
   * far; else only the ways to stop asking that come with a request are offered.
   */
  allowsForConversation: boolean;
  /**
   * Its card says what becomes of a file that is there already; else a write is known to replace
   * it whole.
   */
  tellsOverwriting: boolean;
  /**
   * A no ends its turn, and what is written with it goes out as the next message; else the agent
   * hears of both and works on.
   */
  stopsOnDenial: boolean;
  /**
   * The conversation's stop ends all that goes on in the background too, with no turn running as
   * well; else it is the turn's alone, and each thing there has its own (`can.stopTask`).
   */
  stopsBackground: boolean;
  /** Its engine names what a turn failed for (`failure/`); else its own words are all there is. */
  namesFailures: boolean;
  /**
   * A `/command` is for its program to do; else it is a message like any other, but for those the
   * daemon carries out (`slash/agentCommand.ts`) and `appCommands`.
   */
  takesCommands: boolean;
  /** Those this app has for one whose program takes none, and answers by itself. */
  appCommands: readonly AppCommand[];
  /**
   * The skills, commands and subagents of an account's plugins are in its conversations; else
   * their tools alone.
   */
  takesPluginText: boolean;
  /**
   * Run by the person in a terminal, its program has the account's MCP servers that need a key
   * too; else those are in the app's conversations alone.
   */
  terminalTakesKeys: boolean;
  /** An MCP server is connected again at once, in a turn too; else only when the turn is over. */
  reconnectsInTurn: boolean;
  /** Which MCP servers a conversation has, and how they are, is told. */
  tellsMcpServers: boolean;
  /** How full its context is can be asked for at any time; else its first answer tells. */
  measuresWhenAsked: boolean;
  /** What a subagent asks the person comes with who asks it, said ahead of the question. */
  saysWhoAsks: boolean;
  /**
   * A plan sent back without a word it goes on with by itself; else nothing goes on until the
   * person says what to change.
   */
  plansOnByItself: boolean;
  /**
   * It keeps every prompt sent in a folder, from its terminal too, which ↑ in the box brings back;
   * else ↑ brings back those of the conversation alone.
   */
  keepsPrompts: boolean;
  /**
   * More than one program can have a conversation of its open; else two mix their messages in it,
   * and the person is asked before one that is open elsewhere is taken up.
   */
  sharesConversations: boolean;
  /**
   * What is said in a shared folder can be the same for every account and this computer
   * (docs/conversation-sync.md); else each account keeps its own.
   */
  syncsConversations: boolean;
  /**
   * What a command that goes on has written: asked for while the person looks at it, coming by
   * itself with all else about it, or there only once the command is over.
   */
  commandOutput: 'asked' | 'told' | 'atEnd';
  /**
   * It tells only its model of an image it cannot read: each is tried here before it goes, and
   * one that keeps its message back is told by its place in it, and why.
   */
  triesImages: boolean;
  /**
   * The images of what was said before are for its own program to read, one by one: each is asked
   * for once it is about to be seen. Else the daemon reads its record, and all are fetched.
   */
  readsImagesOnSight: boolean;
  /**
   * Its bridge hands out the images of a message gone back to, to the new conversation; else they
   * are taken along from the one it was said in.
   */
  handsOutImages: boolean;
  /** Its five hours' limit is known as the session's, as its own `/usage` calls it. */
  hasSessionLimit: boolean;
  /** How much of its quota is used is read when somebody asks; else it says so as it works. */
  readsQuotaWhenAsked: boolean;
  /**
   * One that is out of quota may be followed by the same agent of another account, as a card or a
   * notice of this app says; else that is for the person alone to think of.
   */
  offersOtherAccounts: boolean;
  /**
   * The project's setting by which its work goes on with the next account of it by itself once one
   * is out of quota; null where there is nothing to turn on.
   */
  nextAccountSetting: 'switchCodexAccounts' | null;
  /**
   * What it calls a used-up limit is always one of its windows of time, which starts afresh; else
   * the same word may stand for a plan without it, credits that ran out or what a company allows,
   * and only its own sentence says which.
   */
  limitsAreWindows: boolean;
  /** Each conversation open is a program of its own, which takes memory; else one runs them all. */
  hasProgramEach: boolean;
  /**
   * A plugin in its program says hello once that took a conversation up, which holds every message
   * back until then; else nothing says it but the daemon, which knows when it has one open.
   */
  saysHello: boolean;
  /** What going back to a message can take back, as its menu lists it. */
  rewinds: readonly RewindKind[];
  /**
   * It makes a copy of a conversation itself; else this app copies its file, as it does only for
   * the versions of its program that was tried with.
   */
  copiesConversations: boolean;
  /** A copy up to a message can be made while a turn runs; else only between turns. */
  forksWhileBusy: boolean;
  /**
   * Its program makes the worktree a conversation starts in, by defaults and with names of its
   * own; else this app does.
   */
  makesWorktrees: boolean;
  /**
   * What was said can be read at any time: with the account stopped, from the copy this app
   * keeps, and further back once the conversation has ended. Else a conversation has to be taken
   * up for it.
   */
  isReadAnytime: boolean;
  /** The company whose seat an account is signed in with sees how it is used; else nobody does. */
  companySees: boolean;
  /** What it has, and this version of the app does with its conversations. */
  can: Readonly<Record<ChatAction, boolean>>;
}

/** What is offered for a conversation only where whose agent it is with has it. */
export type ChatAction =
  | 'worktree'
  /** Going back to a message, and going on in a copy of the conversation. */
  | 'branch'
  /** Deleting it for good, its agent's own record of it too. */
  | 'delete'
  /** Its builds and tests going where the account has them run: this computer, or its Linux. */
  | 'buildPlace'
  /** What Claude Code has beside its models. */
  | 'ultracode'
  | 'fast'
  | 'outputStyle'
  /** A model in no list, by its id. */
  | 'modelById'
  /** What is said during a turn reaching it in that turn, which is not stopped for it. */
  | 'tellNow'
  /** What a subagent of an earlier turn did, read from the record of its own that it has. */
  | 'pastSubagent'
  /** Stopping one thing in the background, a subagent too, while all else goes on. */
  | 'stopTask';

/** What a command of this app's own opens. */
export type AppCommand = 'new' | 'model' | 'skills' | 'mcp' | 'usage';

/** Going back to before a message: the conversation, the files changed since, or both. */
export type RewindKind = 'both' | 'conversation' | 'files';

const TRAITS: Record<Provider, Traits> = {
  claude: {
    name: 'Claude',
    program: 'Claude Code',
    headlessCommand: 'claude -p',
    command: 'claude',
    hasTerminal: true,
    resumes: ['claude', '--resume'],
    namesConversations: false,
    hasDesktopApp: true,
    effort: 'xhigh',
    models: 'claude.models',
    switchesWithNextMessage: false,
    restsWhenIdle: false,
    listsModes: false,
    keepsModel: true,
    keepsRules: false,
    allowsForConversation: false,
    tellsOverwriting: false,
    stopsOnDenial: false,
    stopsBackground: false,
    namesFailures: false,
    takesCommands: true,
    appCommands: [],
    takesPluginText: true,
    terminalTakesKeys: true,
    reconnectsInTurn: false,
    tellsMcpServers: true,
    measuresWhenAsked: true,
    saysWhoAsks: false,
    plansOnByItself: true,
    keepsPrompts: true,
    sharesConversations: false,
    syncsConversations: true,
    commandOutput: 'asked',
    triesImages: false,
    readsImagesOnSight: false,
    handsOutImages: true,
    hasSessionLimit: true,
    readsQuotaWhenAsked: false,
    offersOtherAccounts: true,
    nextAccountSetting: null,
    limitsAreWindows: true,
    hasProgramEach: true,
    saysHello: true,
    rewinds: ['both', 'conversation', 'files'],
    copiesConversations: false,
    forksWhileBusy: false,
    makesWorktrees: true,
    isReadAnytime: false,
    companySees: true,
    can: {
      worktree: true,
      branch: true,
      delete: true,
      buildPlace: true,
      ultracode: true,
      fast: true,
      outputStyle: true,
      modelById: true,
      tellNow: false,
      pastSubagent: false,
      stopTask: true,
    },
  },
  codex: {
    name: 'Codex',
    program: 'Codex',
    headlessCommand: 'codex exec',
    command: 'codex',
    hasTerminal: false,
    resumes: ['codex', 'resume'],
    namesConversations: true,
    hasDesktopApp: false,
    effort: null,
    models: 'codex.models',
    switchesWithNextMessage: true,
    restsWhenIdle: false,
    listsModes: true,
    keepsModel: false,
    keepsRules: true,
    allowsForConversation: false,
    tellsOverwriting: false,
    stopsOnDenial: false,
    stopsBackground: false,
    namesFailures: false,
    takesCommands: false,
    appCommands: ['new', 'model', 'skills', 'mcp', 'usage'],
    takesPluginText: false,
    terminalTakesKeys: false,
    reconnectsInTurn: true,
    tellsMcpServers: true,
    measuresWhenAsked: true,
    saysWhoAsks: true,
    plansOnByItself: false,
    keepsPrompts: false,
    sharesConversations: true,
    syncsConversations: false,
    commandOutput: 'told',
    triesImages: true,
    readsImagesOnSight: true,
    handsOutImages: true,
    hasSessionLimit: false,
    readsQuotaWhenAsked: true,
    offersOtherAccounts: false,
    nextAccountSetting: 'switchCodexAccounts',
    limitsAreWindows: false,
    hasProgramEach: false,
    saysHello: false,
    rewinds: ['conversation'],
    copiesConversations: true,
    forksWhileBusy: true,
    makesWorktrees: false,
    isReadAnytime: true,
    companySees: false,
    can: {
      worktree: true,
      branch: true,
      delete: true,
      buildPlace: true,
      ultracode: false,
      fast: false,
      outputStyle: false,
      modelById: false,
      tellNow: true,
      pastSubagent: true,
      stopTask: true,
    },
  },
  antigravity: {
    name: 'Antigravity',
    program: 'Antigravity',
    headlessCommand: 'agy -p',
    command: 'agy',
    hasTerminal: false,
    resumes: ['agy', '--conversation'],
    namesConversations: true,
    hasDesktopApp: false,
    effort: null,
    models: 'provider.models',
    switchesWithNextMessage: true,
    restsWhenIdle: true,
    listsModes: true,
    keepsModel: false,
    keepsRules: false,
    allowsForConversation: true,
    tellsOverwriting: true,
    stopsOnDenial: true,
    stopsBackground: true,
    namesFailures: true,
    takesCommands: true,
    appCommands: [],
    takesPluginText: false,
    terminalTakesKeys: true,
    reconnectsInTurn: false,
    tellsMcpServers: false,
    measuresWhenAsked: false,
    saysWhoAsks: false,
    plansOnByItself: false,
    keepsPrompts: false,
    sharesConversations: false,
    syncsConversations: false,
    commandOutput: 'atEnd',
    triesImages: true,
    readsImagesOnSight: true,
    handsOutImages: false,
    hasSessionLimit: false,
    readsQuotaWhenAsked: true,
    offersOtherAccounts: false,
    nextAccountSetting: null,
    limitsAreWindows: false,
    hasProgramEach: true,
    saysHello: false,
    rewinds: ['conversation'],
    copiesConversations: true,
    forksWhileBusy: false,
    makesWorktrees: false,
    isReadAnytime: true,
    companySees: false,
    can: {
      worktree: true,
      branch: true,
      delete: true,
      buildPlace: true,
      ultracode: false,
      fast: false,
      outputStyle: false,
      modelById: false,
      tellNow: true,
      pastSubagent: false,
      stopTask: false,
    },
  },
};

/** What a snapshot, a row of a list or a tab's host says of it: nothing at all for Claude. */
export type SaidProvider = ChatProvider | null | undefined;

/** One left out is Claude, and so is one this version does not know. */
export function providerOf(said: SaidProvider): Provider {
  return isKnownProvider(said) ? said : 'claude';
}

export function isKnownProvider(said: unknown): said is Provider {
  return typeof said === 'string' && Object.hasOwn(TRAITS, said);
}

/** The agent a word names; null for a word this version does not know, or none. */
export function knownProvider(said: unknown): Provider | null {
  return isKnownProvider(said) ? said : null;
}

/** The provider as a tab, a record or a request names it: Claude goes unsaid. */
export function saidProvider(said: SaidProvider): { provider?: Provider } {
  const provider = providerOf(said);
  return provider === 'claude' ? {} : { provider };
}

export function providerName(said: SaidProvider): string {
  return TRAITS[providerOf(said)].name;
}

export function programName(said: SaidProvider): string {
  return TRAITS[providerOf(said)].program;
}

export function headlessCommand(said: SaidProvider): string {
  return TRAITS[providerOf(said)].headlessCommand;
}

export function hasCommand(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].command !== null;
}

/** What opens it in the account of this number: `claude2`. */
export function commandIn(said: SaidProvider, slot: number): string {
  const provider = providerOf(said);
  return `${TRAITS[provider].command ?? provider}${slot}`;
}

export function hasTerminal(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].hasTerminal;
}

/** What takes one of its conversations up in a terminal, `session` where that is known. */
export function resumeCommand(said: SaidProvider, session?: string): readonly string[] {
  const { resumes } = TRAITS[providerOf(said)];
  return session === undefined ? resumes : [...resumes, session];
}

export function namesConversations(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].namesConversations;
}

export function hasDesktopApp(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].hasDesktopApp;
}

export function firstEffort(said: SaidProvider): string | null {
  return TRAITS[providerOf(said)].effort;
}

export function modelsMethod(said: SaidProvider): Traits['models'] {
  return TRAITS[providerOf(said)].models;
}

export function switchesWithNextMessage(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].switchesWithNextMessage;
}

export function listsModes(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].listsModes;
}

export function keepsModel(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].keepsModel;
}

export function keepsRules(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].keepsRules;
}

export function allowsForConversation(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].allowsForConversation;
}

export function tellsOverwriting(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].tellsOverwriting;
}

export function stopsOnDenial(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].stopsOnDenial;
}

export function stopsBackground(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].stopsBackground;
}

export function namesFailures(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].namesFailures;
}

export function takesCommands(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].takesCommands;
}

export function appCommandsOf(said: SaidProvider): readonly AppCommand[] {
  return TRAITS[providerOf(said)].appCommands;
}

export function takesPluginText(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].takesPluginText;
}

export function terminalTakesKeys(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].terminalTakesKeys;
}

export function reconnectsInTurn(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].reconnectsInTurn;
}

export function tellsMcpServers(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].tellsMcpServers;
}

export function measuresWhenAsked(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].measuresWhenAsked;
}

export function saysWhoAsks(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].saysWhoAsks;
}

export function plansOnByItself(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].plansOnByItself;
}

export function keepsPrompts(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].keepsPrompts;
}

export function sharesConversations(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].sharesConversations;
}

export function syncsConversations(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].syncsConversations;
}

export function commandOutputOf(said: SaidProvider): Traits['commandOutput'] {
  return TRAITS[providerOf(said)].commandOutput;
}

export function triesImages(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].triesImages;
}

export function readsImagesOnSight(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].readsImagesOnSight;
}

export function handsOutImages(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].handsOutImages;
}

export function hasSessionLimit(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].hasSessionLimit;
}

export function readsQuotaWhenAsked(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].readsQuotaWhenAsked;
}

export function offersOtherAccounts(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].offersOtherAccounts;
}

export function nextAccountSetting(said: SaidProvider): Traits['nextAccountSetting'] {
  return TRAITS[providerOf(said)].nextAccountSetting;
}

export function restsWhenIdle(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].restsWhenIdle;
}

export function limitsAreWindows(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].limitsAreWindows;
}

export function hasProgramEach(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].hasProgramEach;
}

export function saysHello(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].saysHello;
}

export function rewindsOf(said: SaidProvider): readonly RewindKind[] {
  return TRAITS[providerOf(said)].rewinds;
}

export function copiesConversations(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].copiesConversations;
}

export function forksWhileBusy(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].forksWhileBusy;
}

export function makesWorktrees(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].makesWorktrees;
}

export function isReadAnytime(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].isReadAnytime;
}

export function companySees(said: SaidProvider): boolean {
  return TRAITS[providerOf(said)].companySees;
}

export function canDo(said: SaidProvider, action: ChatAction): boolean {
  return TRAITS[providerOf(said)].can[action];
}

/** All this version knows, in the order they are always listed in. */
export const PROVIDERS = Object.keys(TRAITS) as readonly Provider[];

/** Which of them an account has; one that says nothing has Claude alone. */
export interface ProvidersOfAccount {
  hasClaude?: boolean;
  hasCodex?: boolean;
  hasAntigravity?: boolean;
}

export function providersOf(account: ProvidersOfAccount): readonly Provider[] {
  const has: Record<Provider, boolean | undefined> = {
    claude: account.hasClaude !== false,
    codex: account.hasCodex,
    antigravity: account.hasAntigravity,
  };
  return PROVIDERS.filter((provider) => has[provider]);
}

/** The same said in a request, where Claude alone goes unsaid. */
export function saidProviders(providers: readonly Provider[]): ProvidersOfAccount {
  return {
    ...(providers.includes('claude') ? {} : { hasClaude: false }),
    ...(providers.includes('codex') ? { hasCodex: true } : {}),
    ...(providers.includes('antigravity') ? { hasAntigravity: true } : {}),
  };
}

/** Whether there is a desktop app to open in the account, which is one side it is used from. */
export function offersDesktopApp(account: ProvidersOfAccount): boolean {
  return providersOf(account).some(hasDesktopApp);
}

/** Whether it has conversations that every account and this computer can share. */
export function canSyncConversations(account: ProvidersOfAccount): boolean {
  return providersOf(account).some((provider) => TRAITS[provider].syncsConversations);
}

/** Whom a new conversation is with when nobody says: as the daemon has it, the first there is. */
export function defaultProvider(account: ProvidersOfAccount): Provider {
  return providersOf(account)[0] ?? 'claude';
}

/** Whether this version knows it: where nothing is said it is Claude. */
function isKnown(said: SaidProvider): boolean {
  return !said || Object.hasOwn(TRAITS, said);
}

/** The name of the one that is said, such as on a notice; null for one this version does not know. */
export function saidName(said: SaidProvider): string | null {
  return said && isKnown(said) ? providerName(said) : null;
}

/**
 * Whose agent is said beside a conversation's title, in the account's list and wherever else it is
 * named: each one's where the account has more than one, nobody's where all are with the same. One
 * this version does not know goes unsaid, as calling it Claude would be wrong.
 */
export function namedInList(account: ProvidersOfAccount, said: SaidProvider): Provider | null {
  return isKnown(said) && providersOf(account).length > 1 ? providerOf(said) : null;
}

/**
 * Whose a used-up limit is said to be. Claude's goes unsaid in an account that has no other, as it
 * always did.
 */
export function namedInLimits(account: ProvidersOfAccount, said: SaidProvider): Provider | null {
  return saidProvider(said).provider ?? namedInList(account, said);
}
