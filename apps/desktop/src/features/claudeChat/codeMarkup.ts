import { JS } from './codePrograms';
import {
  BLOCK_COMMENT,
  DQ,
  type Emit,
  HASH_COMMENT,
  IDENT,
  type LanguageSpec,
  LINE_START,
  leading,
  NUMBER,
  r,
  type Sink,
  SLASH_COMMENT,
  SQ,
  TAG_BODY,
  TRIPLE,
  words,
} from './codeRules';

// Markup, styles and data: tags, selectors, keys and sections.

const TAG_PART =
  /\s+|=[ \t]*(?:"[^"]*"?|'[^']*'?|[^\s>"'=]+)?|"[^"]*"?|'[^']*'?|[^\s=>"'/]+|[\s\S]/y;

function tag(text: string, sink: Sink): void {
  const open = text.startsWith('</') ? '</' : '<';
  const name = /^[A-Za-z][\w:.-]*/.exec(text.slice(open.length))?.[0] ?? '';
  sink.push('plain', open);
  sink.push('keyword', name);
  let position = open.length + name.length;
  while (position < text.length) {
    TAG_PART.lastIndex = position;
    const part = TAG_PART.exec(text)?.[0] ?? text.slice(position);
    const first = part[0] ?? '';
    if (first === '=') {
      const value = part.replace(/^=[ \t]*/, '');
      sink.push('plain', part.slice(0, part.length - value.length));
      sink.push('string', value);
    } else if (first === '"' || first === "'") sink.push('string', part);
    else if (/[\s/>]/.test(first)) sink.push('plain', part);
    else sink.push('attr', part);
    position += part.length;
  }
}

function embedded(name: string, spec: () => LanguageSpec): Emit {
  const head = new RegExp(r`^<${name}\b${TAG_BODY}`);
  return (text, sink) => {
    const open = head.exec(text)?.[0] ?? '';
    const close = text.toLowerCase().lastIndexOf(`</${name}`);
    const end = close >= open.length ? close : text.length;
    tag(open, sink);
    sink.scan(text.slice(open.length, end), spec());
    if (end < text.length) tag(text.slice(end), sink);
  };
}

function yamlKey(text: string, sink: Sink): void {
  let rest = text.trimStart();
  sink.push('plain', text.slice(0, text.length - rest.length));
  for (let dash = /^-[ \t]+/.exec(rest); dash; dash = /^-[ \t]+/.exec(rest)) {
    sink.push('meta', '-');
    sink.push('plain', dash[0].slice(1));
    rest = rest.slice(dash[0].length);
  }
  sink.push('attr', rest);
}

const DOCKER_INSTRUCTIONS = words(
  'ADD ARG CMD COPY ENTRYPOINT ENV EXPOSE FROM HEALTHCHECK LABEL MAINTAINER ONBUILD RUN SHELL ' +
    'STOPSIGNAL USER VOLUME WORKDIR',
);

function dockerInstruction(text: string, sink: Sink): void {
  const name = text.trimStart();
  sink.push('plain', text.slice(0, text.length - name.length));
  sink.push(DOCKER_INSTRUCTIONS.has(name.toUpperCase()) ? 'keyword' : 'plain', name);
}

function css(lineComments: boolean): LanguageSpec {
  return {
    rules: [
      ['comment', BLOCK_COMMENT],
      ...(lineComments ? [['comment', r`(?<![:\w\/])\/\/[^\n]*`] as const] : []),
      ['string', DQ],
      ['string', SQ],
      ['keyword', r`@[\w-]+`],
      ['attr', r`\$[\w-]+`],
      // `a:hover {` is a selector; `color: red` and `color:red;` are declarations.
      [
        'attr',
        r`(?:--|-)?[A-Za-z][\w-]*(?=[ \t]*:(?:[ \t]|[^{};\n]{0,200}(?:[;}]|(?<!,)\r?\n|$)))`,
      ],
      ['number', r`#[\da-fA-F]{3,8}\b`],
      ['title', r`[.#][A-Za-z_-][\w-]*`],
      ['number', r`${NUMBER}%?`],
      ['keyword', r`!important\b`],
      ['word', r`-?[A-Za-z_][\w-]*`],
    ],
  };
}

export const CSS = css(false);
export const SCSS = css(true);

export const HTML: LanguageSpec = {
  rules: [
    ['comment', r`<!--[\s\S]*?(?:-->|$)`],
    ['meta', r`<![^>]*>?|<\?[\s\S]*?(?:\?>|$)`],
    [embedded('script', () => JS), r`<script\b${TAG_BODY}[\s\S]*?(?:<\/script\s*>|$)`],
    [embedded('style', () => CSS), r`<style\b${TAG_BODY}[\s\S]*?(?:<\/style\s*>|$)`],
    [tag, r`<\/?[A-Za-z][\w:.-]*${TAG_BODY}`],
    ['meta', r`&#?\w+;`],
  ],
};

export const JSON_SPEC: LanguageSpec = {
  rules: [
    ['comment', SLASH_COMMENT],
    ['comment', BLOCK_COMMENT],
    ['attr', r`"(?:[^"\\\n]|\\.)*"(?=\s*:)`],
    ['attr', r`'(?:[^'\\\n]|\\.)*'(?=\s*:)`],
    ['string', DQ],
    ['string', SQ],
    ['number', NUMBER],
    ['attr', r`[A-Za-z_$][\w$]*(?=\s*:)`],
    ['word', r`[A-Za-z_$][\w$]*`],
  ],
  keywords: words('true false null Infinity NaN'),
};

export const YAML: LanguageSpec = {
  rules: [
    ['comment', r`(?<![^\s])#[^\n]*`],
    [
      yamlKey,
      r`${LINE_START}[ \t]*(?:-[ \t]+)*(?:"(?:[^"\\\n]|\\.)*"|'[^'\n]*'|[^\s#'"?:,\[\]{}&*!|>%@\`-][^\n:#]*)(?=:(?:[ \t]|\r?\n|$))`,
    ],
    [leading('meta'), r`${LINE_START}[ \t]*-(?=[ \t]|\r?\n|$)`],
    ['meta', r`${LINE_START}(?:---|\.\.\.)(?=[ \t]|\r?\n|$)`],
    ['string', r`(?<![^\s\[{,:])(?:"(?:[^"\\\n]|\\.)*"?|'(?:[^'\n]|'')*'?)`],
    ['meta', r`(?<![^\s])(?:[&*][\w-]+|!!?[\w\/-]+)`],
    ['number', NUMBER],
    ['word', r`[A-Za-z_][\w-]*`],
  ],
  keywords: words('true false null'),
  ignoreCase: true,
};

export const TOML: LanguageSpec = {
  rules: [
    ['comment', HASH_COMMENT],
    [leading('comment'), r`${LINE_START}[ \t]*;[^\n]*`],
    [leading('title'), r`${LINE_START}[ \t]*\[\[?[^\[\]\n]*\]\]?(?=[ \t]*(?:[#;]|\r?\n|$))`],
    [
      leading('attr'),
      r`${LINE_START}[ \t]*(?:"[^"\n]*"|'[^'\n]*'|[\w.-]+(?:[ \t]+[\w.-]+)*)(?=[ \t]*=)`,
    ],
    ['string', r`(?<![^\s=\[{,])(?:${TRIPLE}|${DQ}|'[^'\n]*'?)`],
    ['number', NUMBER],
    ['word', IDENT],
  ],
  keywords: words('true false'),
};

export const DOCKERFILE: LanguageSpec = {
  rules: [
    [leading('comment'), r`${LINE_START}[ \t]*#[^\n]*`],
    // A line after a trailing backslash continues the previous instruction.
    [dockerInstruction, r`(?:^|(?<=(?:^|[^\\\r])\r?\n))[ \t]*[A-Za-z]+(?=[ \t]|\r?\n|$)`],
    ['attr', r`\$(?:\{[^}\n]*\}?|[A-Za-z_]\w*)`],
    ['string', DQ],
    ['string', SQ],
    ['number', NUMBER],
    ['word', IDENT],
  ],
  keywords: words('AS'),
};

export const MAKEFILE: LanguageSpec = {
  rules: [
    ['comment', HASH_COMMENT],
    [leading('attr'), r`${LINE_START}[ \t]*[A-Za-z_][\w.-]*(?=[ \t]*[:?+!]?=)`],
    ['title', r`${LINE_START}[^\s:#=][^:#=\n]*(?=:(?!=))`],
    ['attr', r`\$(?:\([^)\n]*\)?|\{[^}\n]*\}?|\$?[A-Za-z_]\w*|[@<^?*%+|])`],
    ['string', DQ],
    ['string', SQ],
    ['word', r`[A-Za-z_][\w-]*`],
  ],
  keywords: words(
    'ifeq ifneq ifdef ifndef else endif define endef include sinclude override export unexport vpath',
  ),
};
