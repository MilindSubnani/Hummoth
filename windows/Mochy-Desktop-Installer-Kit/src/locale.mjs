export const DEFAULT_LOCALE = "en";
export const SUPPORTED_LOCALES = Object.freeze([
  {code:"en", name:"English"}, {code:"pt-BR", name:"Português (Brasil)"},
  {code:"fr", name:"Français"}, {code:"ko", name:"한국어"}, {code:"es-419", name:"Español (Latinoamérica)"}
].map(Object.freeze));

/** Resolve only explicit, known codes. Unknown values must not overwrite preferences. */
export function canonicalLocale(value) {
  if (typeof value !== "string") return null;
  const v = value.trim().replaceAll("_","-").toLowerCase();
  const match = SUPPORTED_LOCALES.find(x=>x.code.toLowerCase()===v);
  if (match) return match.code;
  // Compatibility with common earlier keys for the same language family.
  const aliases = {"pt":"pt-BR", "es":"es-419", "en-us":"en", "en-gb":"en",
    "fr-fr":"fr", "ko-kr":"ko"};
  return Object.hasOwn(aliases,v) ? aliases[v] : null;
}
/** On first launch use the installer seed; on upgrades retain the existing supported preference. */
export function resolveAppLocale(storedLocale, installerSeed) {
  return canonicalLocale(storedLocale) ?? canonicalLocale(installerSeed) ?? DEFAULT_LOCALE;
}
/** Reference app-side integration using the app's existing settings repository and translation service. */
export async function initializeAppLocale({readPreference, writePreference, readInstallerSeed, applyLocale}) {
  const stored = await readPreference();
  const supportedStored = canonicalLocale(stored);
  const seed = supportedStored ? null : await readInstallerSeed();
  const locale = resolveAppLocale(stored,seed);
  // Do not overwrite unknown values left by newer app versions; report fallback to caller.
  if(stored === null || stored === undefined || stored === "") await writePreference(locale);
  await applyLocale(locale);
  return locale;
}
export async function changeAppLocale(value,{writePreference,applyLocale}) {
  const locale=canonicalLocale(value);
  if(!locale) throw new TypeError("UNSUPPORTED_LOCALE");
  // The real repository should persist atomically. The app service handles full translation updates.
  await writePreference(locale);
  await applyLocale(locale);
  return locale;
}
