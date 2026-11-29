import {
  BACKTICK,
  BLOCK_COMMENT,
  DECORATOR,
  DQ,
  DQ_LINES,
  HASH_COMMENT,
  IDENT,
  type LanguageSpec,
  LINE_START,
  leading,
  NUMBER,
  PREPROCESSOR,
  REGEX_LITERAL,
  type Rule,
  r,
  SLASH_COMMENT,
  SQ,
  SQ_LINES,
  TRIPLE,
  TRIPLE_DQ,
  words,
} from './codeRules';

// Programming languages: keywords, types and the shapes of their strings and comments.

const PS_OPERATORS = words(
  'eq ne gt ge lt le like notlike match notmatch contains notcontains in notin replace split join ' +
    'and or not xor is isnot as band bor f',
);
const PS_CONSTANTS = words('$true $false $null');

export const JS: LanguageSpec = {
  rules: [
    ['comment', SLASH_COMMENT],
    ['comment', BLOCK_COMMENT],
    ['string', BACKTICK],
    ['string', DQ],
    ['string', SQ],
    ['string', REGEX_LITERAL],
    ['meta', r`@[A-Za-z_$][\w$.]*`],
    ['number', NUMBER],
    ['word', r`[A-Za-z_$][\w$]*`],
  ],
  keywords: words(
    'abstract as async await break case catch class const continue debugger declare default delete ' +
      'do else enum export extends false finally for from function if implements import in infer ' +
      'instanceof interface is keyof let namespace new null of override private protected public ' +
      'readonly return satisfies static super switch this throw true try type typeof undefined var ' +
      'while with yield',
  ),
  types: words('string number boolean void never unknown any bigint symbol object'),
  pascalTypes: true,
};

export const RUST: LanguageSpec = {
  rules: [
    ['comment', SLASH_COMMENT],
    ['comment', BLOCK_COMMENT],
    ['meta', r`#!?\[[^\]\n]*\]?`],
    ['string', r`\bb?r(?:"[^"]*"?|#"[\s\S]*?(?:"#|$)|##"[\s\S]*?(?:"##|$))`],
    ['string', r`(?:\bb)?"(?:[^"\\]|\\[\s\S])*"?`],
    ['string', r`(?:\bb)?'(?:[^'\\\n]|\\(?:u\{[\da-fA-F_]{1,6}\}|x[\da-fA-F]{2}|[^\n]))'`],
    ['keyword', r`'[A-Za-z_]\w*`],
    ['title', r`[A-Za-z_]\w*!(?=[ \t]*[(\[{])`],
    ['number', NUMBER],
    ['word', IDENT],
  ],
  keywords: words(
    'as async await break const continue crate dyn else enum extern false fn for if impl in let loop ' +
      'match mod move mut pub ref return self static struct super trait true type union unsafe use ' +
      'where while yield',
  ),
  types: words('u8 u16 u32 u64 u128 i8 i16 i32 i64 i128 f32 f64 usize isize bool char str Self'),
  pascalTypes: true,
};

export const PYTHON: LanguageSpec = {
  rules: [
    ['comment', HASH_COMMENT],
    ['string', r`(?:\b[rRbBuUfF]{1,2})?(?:${TRIPLE}|${DQ}|${SQ})`],
    ['meta', DECORATOR],
    ['number', NUMBER],
    ['word', IDENT],
  ],
  keywords: words(
    'and as assert async await break class continue def del elif else except finally for from ' +
      'global if import in is lambda nonlocal not or pass raise return try while with yield True ' +
      'False None self',
  ),
  types: words('int float complex str bytes bytearray bool list tuple dict set frozenset object'),
  pascalTypes: true,
};

export const GO: LanguageSpec = {
  rules: [
    ['comment', SLASH_COMMENT],
    ['comment', BLOCK_COMMENT],
    ['string', r`\`[^\`]*\`?`],
    ['string', DQ],
    ['string', SQ],
    ['number', NUMBER],
    ['word', IDENT],
  ],
  keywords: words(
    'break case chan const continue default defer else fallthrough for func go goto if import ' +
      'interface map package range return select struct switch type var nil true false iota',
  ),
  types: words(
    'bool byte complex64 complex128 error float32 float64 int int8 int16 int32 int64 rune string ' +
      'uint uint8 uint16 uint32 uint64 uintptr any',
  ),
  pascalTypes: true,
};

function cLike(keywords: string, types: string, extra: readonly Rule[] = []): LanguageSpec {
  return {
    rules: [
      ['comment', SLASH_COMMENT],
      ['comment', BLOCK_COMMENT],
      ...extra,
      ['string', DQ],
      ['string', SQ],
      ['meta', DECORATOR],
      ['number', NUMBER],
      ['word', IDENT],
    ],
    keywords: words(keywords),
    types: words(types),
    pascalTypes: true,
  };
}

const C_KEYWORDS =
  'auto break case const continue default do else enum extern for goto if inline register ' +
  'restrict return sizeof static struct switch typedef union volatile while NULL';
const C_TYPES =
  'void char short int long float double signed unsigned bool size_t ssize_t ptrdiff_t wchar_t ' +
  'int8_t int16_t int32_t int64_t uint8_t uint16_t uint32_t uint64_t intptr_t uintptr_t';

export const C = cLike(
  `${C_KEYWORDS} alignas alignof catch class concept consteval constexpr constinit co_await ` +
    'co_return co_yield decltype delete explicit export false final friend mutable namespace new ' +
    'noexcept nullptr operator override private protected public requires static_assert ' +
    'static_cast dynamic_cast reinterpret_cast const_cast template this thread_local throw true ' +
    'try typeid typename using virtual',
  C_TYPES,
  [[leading('meta'), PREPROCESSOR]],
);

export const OBJC = cLike(
  `${C_KEYWORDS} self super nil Nil YES NO`,
  `${C_TYPES} id instancetype BOOL`,
  [[leading('meta'), PREPROCESSOR]],
);

export const CSHARP = cLike(
  'abstract as async await base break case catch checked class const continue default delegate ' +
    'do else enum event explicit extern false finally fixed for foreach get goto if implicit in ' +
    'init interface internal is lock namespace new null operator out override params private ' +
    'protected public readonly record ref required return sealed set sizeof stackalloc static ' +
    'struct switch this throw true try typeof unchecked unsafe using var virtual volatile when ' +
    'where while with yield',
  'bool byte sbyte char decimal double float int uint long ulong short ushort object string void ' +
    'dynamic nint nuint',
  [
    [leading('meta'), PREPROCESSOR],
    ['string', r`\$?@"(?:[^"]|"")*"?`],
  ],
);

export const JAVA = cLike(
  'abstract assert break case catch class const continue default do else enum extends false final ' +
    'finally for goto if implements import instanceof interface native new null package permits ' +
    'private protected public record return sealed static strictfp super switch synchronized this ' +
    'throw throws transient true try var volatile while yield',
  'boolean byte char double float int long short void',
  [['string', TRIPLE_DQ]],
);

export const KOTLIN = cLike(
  'abstract annotation as break by catch class companion const constructor continue data do else ' +
    'enum false final finally for fun if import in init inline interface internal is lateinit null ' +
    'object open operator out override package private protected public return sealed super ' +
    'suspend this throw true try typealias val var vararg when where while',
  '',
  [['string', TRIPLE_DQ]],
);

export const SWIFT = cLike(
  'actor any as associatedtype async await break case catch class continue default defer deinit ' +
    'do else enum extension fallthrough false fileprivate for func guard if import in init inout ' +
    'internal is let nil open operator private protocol public repeat rethrows return self some ' +
    'static struct subscript super switch throw throws true try typealias var where while',
  '',
  [['string', TRIPLE_DQ]],
);

const GENERIC_KEYWORDS = words(
  'if else for while do return break continue switch case default function fn func def class ' +
    'struct enum interface trait impl import export from package module let const var val static ' +
    'public private protected new this self super true false null nil try catch finally throw ' +
    'async await yield extends implements',
);

export const GENERIC: LanguageSpec = {
  ...cLike('', '', [['string', BACKTICK]]),
  keywords: GENERIC_KEYWORDS,
  types: undefined,
};

export const SCRIPT: LanguageSpec = {
  rules: [
    ['comment', HASH_COMMENT],
    ['string', DQ_LINES],
    ['string', SQ_LINES],
    ['number', NUMBER],
    ['word', IDENT],
  ],
  keywords: GENERIC_KEYWORDS,
  pascalTypes: true,
};

export const PHP: LanguageSpec = {
  rules: [
    ['meta', r`<\?(?:php|=)?|\?>`],
    ['comment', SLASH_COMMENT],
    ['comment', BLOCK_COMMENT],
    ['meta', r`#\[[^\]\n]*\]?`],
    ['comment', HASH_COMMENT],
    ['attr', r`\$[A-Za-z_]\w*`],
    ['string', DQ_LINES],
    ['string', SQ_LINES],
    ['number', NUMBER],
    ['word', IDENT],
  ],
  keywords: words(
    'abstract and array as break callable case catch class clone const continue declare default do ' +
      'echo else elseif empty enum extends final finally fn for foreach function global goto if ' +
      'implements include include_once instanceof insteadof interface isset list match namespace ' +
      'new or print private protected public readonly require require_once return static switch ' +
      'throw trait try unset use var while xor yield true false null TRUE FALSE NULL self parent',
  ),
  types: words('int float string bool void mixed never object iterable'),
  pascalTypes: true,
};

export const RUBY: LanguageSpec = {
  rules: [
    ['comment', r`${LINE_START}=begin\b[\s\S]*?(?:\n=end\b[^\n]*|$)`],
    ['comment', HASH_COMMENT],
    ['string', DQ_LINES],
    ['string', SQ_LINES],
    ['string', r`(?<![:\w]):[A-Za-z_]\w*[?!]?`],
    ['attr', r`@@?[A-Za-z_]\w*|\$[A-Za-z_]\w*`],
    ['number', NUMBER],
    ['word', r`[A-Za-z_]\w*[?!]?`],
  ],
  keywords: words(
    'alias and begin break case class def defined? do else elsif end ensure false for if in module ' +
      'next nil not or redo rescue retry return self super then true undef unless until when while ' +
      'yield require require_relative attr_accessor attr_reader attr_writer private protected ' +
      'public raise',
  ),
  pascalTypes: true,
};

export const LUA: LanguageSpec = {
  rules: [
    ['comment', r`--\[\[[\s\S]*?(?:\]\]|$)`],
    ['comment', r`--[^\n]*`],
    ['string', r`\[\[[\s\S]*?(?:\]\]|$)`],
    ['string', DQ],
    ['string', SQ],
    ['number', NUMBER],
    ['word', IDENT],
  ],
  keywords: words(
    'and break do else elseif end false for function goto if in local nil not or repeat return ' +
      'then true until while self',
  ),
};

export const SQL: LanguageSpec = {
  rules: [
    ['comment', r`--[^\n]*`],
    ['comment', BLOCK_COMMENT],
    ['string', r`'(?:[^']|'')*'?`],
    ['string', r`"(?:[^"]|"")*"?`],
    ['string', r`\`[^\`\n]*\`?`],
    ['attr', r`[@$][A-Za-z_]\w*|(?<!:):[A-Za-z_]\w*|\$\d+`],
    ['number', NUMBER],
    ['word', IDENT],
  ],
  keywords: words(
    'add all alter and any as asc begin between by cascade case check column commit constraint ' +
      'create cross database default delete desc distinct drop else end exists explain false ' +
      'foreign from full grant group having if in index inner insert intersect into is join key ' +
      'left like limit not null offset on or order outer primary references replace returning ' +
      'revoke right rollback schema select set table then to transaction trigger true truncate ' +
      'union unique update using values view when where with',
  ),
  types: words(
    'bigint blob bool boolean char date datetime decimal double float int integer interval json ' +
      'jsonb numeric real serial smallint text time timestamp timestamptz uuid varchar',
  ),
  ignoreCase: true,
};

export const POWERSHELL: LanguageSpec = {
  rules: [
    ['comment', r`<#[\s\S]*?(?:#>|$)`],
    ['comment', HASH_COMMENT],
    ['string', r`@"[\s\S]*?(?:\n"@|$)|@'[\s\S]*?(?:\n'@|$)`],
    ['string', r`"(?:[^"\`]|\`[\s\S]|"")*"?`],
    ['string', r`'(?:[^']|'')*'?`],
    [
      (text, sink) => sink.push(PS_CONSTANTS.has(text.toLowerCase()) ? 'keyword' : 'attr', text),
      r`\$(?:\{[^}\n]*\}?|[A-Za-z_]\w*(?::[A-Za-z_]\w*)?|[?$^_])`,
    ],
    ['type', r`\[[A-Za-z][\w.]*(?:\[\])?\]`],
    ['title', r`\b[A-Za-z]+(?:-[A-Za-z]+)+`],
    [
      (text, sink) =>
        sink.push(PS_OPERATORS.has(text.slice(1).toLowerCase()) ? 'keyword' : 'plain', text),
      r`(?<![\w-])-[A-Za-z]+`,
    ],
    ['number', NUMBER],
    ['word', IDENT],
  ],
  keywords: words(
    'begin break catch class continue data do dynamicparam else elseif end enum exit filter finally ' +
      'for foreach function if in param process return switch throw trap try until using while',
  ),
  ignoreCase: true,
};
