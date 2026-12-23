import { IntlMessageFormat } from 'intl-messageformat';
import { describe, expect, it } from 'vitest';
import type { Language } from '@/ipc/types';
import { LANGUAGES, languageFromLocale, resolveLanguage } from './index';
import { resources } from './resources';

type Tree = { [key: string]: string | Tree };

function flatten(tree: Tree, prefix = ''): Map<string, string> {
  const entries = new Map<string, string>();
  for (const [key, value] of Object.entries(tree)) {
    const path = prefix ? `${prefix}.${key}` : key;
    if (typeof value === 'string') entries.set(path, value);
    else for (const [child, text] of flatten(value, path)) entries.set(child, text);
  }
  return entries;
}

interface Parsed {
  arguments: Set<string>;
  literals: string[];
}

// Walks the ICU syntax tree: arguments by name, and the literal text a reader sees.
function parse(message: string, locale: string): Parsed {
  const result: Parsed = { arguments: new Set(), literals: [] };
  const visit = (elements: unknown[]) => {
    for (const element of elements as { type: number; value: string; options?: object }[]) {
      if (element.type === 0) result.literals.push(element.value);
      else if (element.type !== 7) result.arguments.add(element.value);
      if (element.options) {
        for (const option of Object.values(element.options) as { value: unknown[] }[]) {
          visit(option.value);
        }
      }
    }
  };
  visit(new IntlMessageFormat(message, locale, undefined, { ignoreTag: true }).getAst());
  return result;
}

const tags = (message: string) =>
  [...message.matchAll(/<\/?([a-z0-9]+)>/g)].map((match) => match[0]).sort();

const texts = Object.fromEntries(
  LANGUAGES.map((language) => [
    language,
    flatten(resources[language].translation as unknown as Tree),
  ]),
) as Record<Language, Map<string, string>>;
const en = texts.en;

/** The languages written with CJK characters and full-width punctuation. */
const CJK: readonly Language[] = ['zh-TW', 'zh-CN', 'ja'];
const CJK_CHARACTER = '[\\u3040-\\u30ff\\u3400-\\u4dbf\\u4e00-\\u9fff]';
const BETWEEN_CJK_AND_LATIN = new RegExp(`${CJK_CHARACTER}[A-Za-z0-9]|[A-Za-z0-9]${CJK_CHARACTER}`);
const HALF_WIDTH = new RegExp(`[,;!?()]|${CJK_CHARACTER}:`);

/** Common characters that only Traditional Chinese writes; Simplified has other forms. */
const TRADITIONAL_ONLY = /[們這個會設帳檔資網號開關啟選錄時對與為無確認請點擊單體譯傳載說]/;

const literals = (language: Language) =>
  [...texts[language]].flatMap(([key, text]) =>
    parse(text, language).literals.map((literal) => [key, literal] as const),
  );

describe('translations', () => {
  it('have the same keys in every language', () => {
    const keys = [...en.keys()].sort();
    for (const language of LANGUAGES) expect([...texts[language].keys()].sort()).toEqual(keys);
  });

  it('are never empty', () => {
    for (const language of LANGUAGES) {
      for (const [key, text] of texts[language]) {
        expect(text.trim(), `${language} ${key}`).not.toBe('');
      }
    }
  });

  it('use the same ICU arguments and tags in every language', () => {
    for (const [key, english] of en) {
      const expected = [...parse(english, 'en').arguments].sort();
      for (const language of LANGUAGES) {
        const text = texts[language].get(key) ?? '';
        expect([...parse(text, language).arguments].sort(), `${language} ${key}`).toEqual(expected);
        expect(tags(text), `${language} ${key}`).toEqual(tags(english));
      }
    }
  });

  it('use full-width punctuation in Chinese and Japanese', () => {
    for (const language of CJK) {
      for (const [key, literal] of literals(language)) {
        expect(literal, `${language} ${key}`).not.toMatch(HALF_WIDTH);
      }
    }
  });

  it('put a space between CJK characters and Latin letters or digits', () => {
    for (const language of CJK) {
      for (const [key, literal] of literals(language)) {
        expect(literal, `${language} ${key}`).not.toMatch(BETWEEN_CJK_AND_LATIN);
      }
    }
  });

  it('quote the way each language does', () => {
    for (const [key, text] of texts['zh-CN']) expect(text, key).not.toMatch(/[「」『』]/);
    for (const [key, text] of texts.ja) expect(text, key).not.toMatch(/[“”]/);
  });

  it('write Simplified Chinese with Simplified characters', () => {
    for (const [key, text] of texts['zh-CN']) {
      // Each language is named in its own script, 繁體中文 included.
      if (key === 'settings.general.languageZhTW') continue;
      expect(text, key).not.toMatch(TRADITIONAL_ONLY);
    }
  });

  it('say what happens to a sandbox as Simplified Chinese does', () => {
    for (const [key, text] of texts['zh-CN']) expect(text, key).not.toMatch(/搬移|资料都还在/);
  });

  it('avoid straight apostrophes, which ICU treats as quoting', () => {
    for (const language of LANGUAGES) {
      for (const [key, text] of texts[language]) {
        expect(text, `${language} ${key}`).not.toContain("'");
      }
    }
  });

  it('spell cancelled and cancelling one way in English', () => {
    for (const [key, text] of en) expect(text, key).not.toMatch(/cancel(ed|ing)\b/i);
  });

  it('set the name of a mode off from the sentence it is in', () => {
    const quoted = { en: '“{mode}”', 'zh-CN': '“{mode}”', 'zh-TW': '「{mode}」', ja: '「{mode}」' };
    for (const language of LANGUAGES) {
      const sentences = [...texts[language]].filter(([, text]) => /{mode}.*[.。]/.test(text));
      expect(sentences.length).toBeGreaterThan(0);
      for (const [key, text] of sentences) {
        expect(text, `${language} ${key}`).toContain(quoted[language]);
      }
    }
  });

  it('say of a message in line that it will be sent', () => {
    for (const [key, text] of en) expect(text, key).not.toMatch(/still waiting .*(is|are) sent\b/);
  });

  it('call compacting a conversation in 協作 what the conversation itself calls it', () => {
    for (const language of LANGUAGES) {
      const compacting = texts[language].get('chat.statusCompacting') ?? '';
      expect(compacting).not.toBe('');
      for (const key of ['crew.stage.compacting', 'crew.delay.compacting']) {
        expect(texts[language].get(key), `${language} ${key}`).toContain(compacting);
      }
    }
  });

  it('call sending 发送 in the Simplified conversation view', () => {
    for (const [key, text] of texts['zh-CN']) {
      if (key.startsWith('chat.')) expect(text, key).not.toContain('送出');
    }
  });
});

describe('the system language', () => {
  it('tells Chinese scripts and regions apart', () => {
    const cases: [string, Language][] = [
      ['zh-Hans-CN', 'zh-CN'],
      ['zh-Hans', 'zh-CN'],
      ['zh-CN', 'zh-CN'],
      ['zh-SG', 'zh-CN'],
      ['zh_CN.UTF-8', 'zh-CN'],
      ['zh-Hant-TW', 'zh-TW'],
      ['zh-Hant-HK', 'zh-TW'],
      ['zh-TW', 'zh-TW'],
      ['zh-HK', 'zh-TW'],
      ['zh', 'zh-TW'],
      ['ja-JP', 'ja'],
      ['ja', 'ja'],
      ['en-GB', 'en'],
      ['fr-FR', 'en'],
      ['jav', 'en'],
    ];
    for (const [locale, language] of cases)
      expect(languageFromLocale(locale), locale).toBe(language);
  });

  it('counts only the first system locale, unless a language was picked', () => {
    expect(resolveLanguage('system', ['ja-JP', 'zh-Hant-TW'])).toBe('ja');
    expect(resolveLanguage('system', [])).toBe('en');
    expect(resolveLanguage('zh-CN', ['ja-JP'])).toBe('zh-CN');
  });
});
