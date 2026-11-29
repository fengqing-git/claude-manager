import type { CodeTokenKind } from './codeTokens';

// What every language's rules are made of: the scanner's types and the fragments they share.

export interface Sink {
  push(kind: CodeTokenKind, text: string): void;
  scan(text: string, spec: LanguageSpec): void;
}

export type Emit = CodeTokenKind | 'word' | ((text: string, sink: Sink) => void);

/** One scanner alternative. Sources use only non-capturing groups, so group n is rule n. */
export type Rule = readonly [emit: Emit, source: string];

export interface LanguageSpec {
  readonly rules: readonly Rule[];
  readonly keywords?: ReadonlySet<string>;
  readonly types?: ReadonlySet<string>;
  /** PascalCase names read as types. */
  readonly pascalTypes?: boolean;
  /** Keywords and types match in any letter case. */
  readonly ignoreCase?: boolean;
}

export const words = (list: string): ReadonlySet<string> => new Set(list.split(' '));
export const r = String.raw;

// Unclosed comments and strings run to the end instead of failing, so no alternative ever
// rescans text that a later attempt reads again: every scanner stays linear.
export const LINE_START = r`(?:^|(?<=\n))`;
export const SLASH_COMMENT = r`\/\/[^\n]*`;
export const BLOCK_COMMENT = r`\/\*[\s\S]*?(?:\*\/|$)`;
export const HASH_COMMENT = r`#[^\n]*`;
export const DQ = r`"(?:[^"\\\n]|\\.)*"?`;
export const SQ = r`'(?:[^'\\\n]|\\.)*'?`;
export const DQ_LINES = r`"(?:[^"\\]|\\[\s\S])*"?`;
export const SQ_LINES = r`'(?:[^'\\]|\\[\s\S])*'?`;
export const BACKTICK = r`\`(?:[^\`\\]|\\[\s\S])*\`?`;
export const TRIPLE_DQ = r`"""[\s\S]*?(?:"""|$)`;
export const TRIPLE = r`"""(?:[^\\]|\\[\s\S])*?(?:"""|$)|'''(?:[^\\]|\\[\s\S])*?(?:'''|$)`;
export const NUMBER = r`\b(?:0[xX][\da-fA-F_]+|0[bB][01_]+|0[oO][0-7_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d[\d_]*)?)\w*`;
export const IDENT = r`[A-Za-z_]\w*`;
export const DECORATOR = r`@[A-Za-z_][\w.]*`;
export const PREPROCESSOR = r`${LINE_START}[ \t]*#[ \t]*[A-Za-z]+(?:[ \t]*<[^>\n]*>?)?`;
export const TAG_BODY = r`(?:[^<>"']|"[^"]*"?|'[^']*'?)*>?`;
// A slash opens a regex only where a value may start, so division stays plain.
export const REGEX_LITERAL = r`\/(?<=(?:^|[(,=:\[!&|?{};\n]|\breturn)[ \t]{0,40}\/)(?![*\/])(?:[^\/\\\n\[]|\\.|\[(?:[^\]\\\n]|\\.)*\]?)+\/?[a-z]*`;

export function leading(kind: CodeTokenKind): Emit {
  return (text, sink) => {
    const indent = text.length - text.trimStart().length;
    sink.push('plain', text.slice(0, indent));
    sink.push(kind, text.slice(indent));
  };
}
