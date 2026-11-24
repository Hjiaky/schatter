import en from '../locales/en';
import de from '../locales/de';

// The words of the interface. English is the source (locales/en); every other language is
// held to its keys by the compiler and to its placeholders by scripts/i18n.check.mjs.
// How to add a language: docs/ARCHITECTURE.md, "Languages".

export type Key = keyof typeof en;
export type Params = Record<string, string | number>;

/** The languages one can pick, each under its own name. */
export const LOCALES = [
  { id: 'en', name: 'English' },
  { id: 'de', name: 'Deutsch' },
] as const;
export type Locale = (typeof LOCALES)[number]['id'];

// ponytail: every language is part of the first load, some 40 KB of text each before it is
// compressed, though a person reads one. Fine for two. With many, the way up is to load the
// chosen one by itself and to keep only English in the page, which `t` falls back to.
const TABLES: Record<Locale, Record<Key, string>> = { en, de };
const isLocale = (v: unknown): v is Locale => LOCALES.some((l) => l.id === v);

/** The first of the browser's languages there are words for; English where there is none. */
function systemLocale(): Locale {
  const wanted = typeof navigator === 'undefined' ? [] : (navigator.languages ?? [navigator.language]);
  for (const tag of wanted) {
    const base = String(tag).toLowerCase().split('-')[0];
    if (isLocale(base)) return base;
  }
  return 'en';
}

class I18n {
  /** What the settings say: a language, or `system` to follow the browser. */
  choice = $state<Locale | 'system'>('system');
  locale = $derived<Locale>(this.choice === 'system' ? systemLocale() : this.choice);

  /** Takes the setting as it was stored; anything that is no language follows the system. */
  use(choice: unknown) {
    this.choice = isLocale(choice) ? choice : 'system';
    if (typeof document !== 'undefined') document.documentElement.lang = this.locale;
  }
}

export const i18n = new I18n();

const fill = (text: string, params?: Params) =>
  params ? text.replace(/\{(\w+)\}/g, (whole, name: string) => (name in params ? String(params[name]) : whole)) : text;

/**
 * The text under `key` in the language in use, with `{name}` filled in from `params`.
 * It reads the language, so markup and `$derived` that call it follow a change of language.
 * A text kept in a variable does not: keep the key, and call `t` where it is shown.
 */
export function t(key: Key, params?: Params): string {
  return fill(TABLES[i18n.locale][key] ?? en[key] ?? key, params);
}

/** Keys that come in a form for each number: `x_one`, `x_other`, and whatever a language needs besides. */
export type CountKey = Key extends infer K ? (K extends `${infer Base}_other` ? Base : never) : never;

const rules = new Map<Locale, Intl.PluralRules>();

/**
 * The text for `count` things: `key_one`, `key_other`, … by the rules of the language in use.
 * `{count}` is filled in with the number as that language writes it.
 */
export function tn(key: CountKey, count: number, params?: Params): string {
  const locale = i18n.locale;
  let rule = rules.get(locale);
  if (!rule) rules.set(locale, (rule = new Intl.PluralRules(locale)));
  const table = TABLES[locale] as Record<string, string | undefined>;
  const text = table[`${key}_${rule.select(count)}`] ?? table[`${key}_other`] ?? (en as Record<string, string>)[`${key}_other`] ?? key;
  return fill(text, { count: formatNumber(count), ...params });
}

/** A piece of a text for markup: plain words, or the words inside `<name>…</name>`. */
export type Part = { tag: string | null; text: string };

/**
 * The text under `key` cut where it names markup: `Read <link>the rules</link> first.` gives
 * three parts. `components/T.svelte` draws them; a tag never becomes HTML by itself.
 * The text is cut before `params` are filled in, so a name that happens to contain
 * `<link>` stays a name.
 */
export function parts(key: Key, params?: Params): Part[] {
  const text = TABLES[i18n.locale][key] ?? en[key] ?? key;
  const out: Part[] = [];
  let last = 0;
  for (const m of text.matchAll(/<(\w+)>(.*?)<\/\1>/g)) {
    if (m.index > last) out.push({ tag: null, text: fill(text.slice(last, m.index), params) });
    out.push({ tag: m[1], text: fill(m[2], params) });
    last = m.index + m[0].length;
  }
  if (last < text.length) out.push({ tag: null, text: fill(text.slice(last), params) });
  return out;
}

const formats = new Map<string, Intl.DateTimeFormat>();

/** A date format in the language in use; made once for each language and shape. */
export function dateFormat(name: string, options: Intl.DateTimeFormatOptions): Intl.DateTimeFormat {
  const id = `${i18n.locale} ${name}`;
  let format = formats.get(id);
  if (!format) formats.set(id, (format = new Intl.DateTimeFormat(i18n.locale, options)));
  return format;
}

/** A number as the language in use writes it: 1,234.5 or 1.234,5. */
export function formatNumber(n: number, options?: Intl.NumberFormatOptions): string {
  return new Intl.NumberFormat(i18n.locale, options).format(n);
}
