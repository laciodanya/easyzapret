import { countries, hasFlag } from "country-flag-icons";

const regionNames = {
  en: new Intl.DisplayNames("en", { type: "region" }),
  ru: new Intl.DisplayNames("ru", { type: "region" }),
};

export function searchText(text: string) {
  return text.toLowerCase().normalize("NFD").replace(/\p{M}/gu, "").replace(/ё/g, "е");
}

const words = (text: string) => searchText(text).match(/[\p{L}\p{N}]+/gu)?.join(" ") ?? "";
const namedRegions = new Map<string, string>();
for (const code of countries) {
  if (code.length !== 2) continue;
  for (const names of Object.values(regionNames)) {
    const name = names.of(code);
    if (name && name !== code) namedRegions.set(words(name), code);
  }
}

// Provider labels often use familiar short names which differ from CLDR names.
const aliases: Record<string, string[]> = {
  AE: ["UAE", "ОАЭ", "Dubai", "Дубай"],
  DE: ["Deutschland", "Frankfurt", "Франкфурт", "Berlin", "Берлин"],
  FI: ["Suomi", "Helsinki", "Хельсинки"],
  FR: ["Paris", "Париж"], GB: ["UK", "Great Britain", "Britain", "Британия", "London", "Лондон"],
  HK: ["Hong Kong", "Гонконг"], JP: ["Tokyo", "Токио"],
  KR: ["South Korea", "Южная Корея"], NL: ["Holland", "Голландия", "Amsterdam", "Амстердам"],
  PL: ["Warsaw", "Варшава"], RU: ["РФ", "Moscow", "Москва"],
  SE: ["Stockholm", "Стокгольм"], TR: ["Turkey", "Istanbul", "Стамбул"],
  US: ["USA", "USA West", "USA East", "США", "Соединенные Штаты Америки", "New York", "Нью Йорк"],
};
for (const [code, names] of Object.entries(aliases)) {
  for (const name of names) namedRegions.set(words(name), code);
}
const maxNameLength = Math.max(...Array.from(namedRegions.keys(), (name) => name.split(" ").length));
const flagEmoji = /[\u{1F1E6}-\u{1F1FF}]{2}/gu;

export function countryName(code: string, language: string) {
  return regionNames[language.startsWith("ru") ? "ru" : "en"].of(code) ?? code;
}

export function serverLocation(name: string) {
  const flags = Array.from(name.matchAll(flagEmoji), ([flag]) =>
    Array.from(flag, (char) => String.fromCharCode(char.codePointAt(0)! - 0x1f1e6 + 65)).join(""));
  if (flags.length) {
    const [code] = flags;
    if (!hasFlag(code) || flags.some((flag) => flag !== code)) return { code: null, label: name };
    return { code, label: name.replace(flagEmoji, "").trim() };
  }

  // An endpoint's domain suffix identifies its registrar, not the VPN exit.
  if (/^[\w.-]+\.[a-z]{2,}(:\d+)?$/i.test(name.trim())) return { code: null, label: name };
  const tokens = words(name).split(" ");
  for (let length = Math.min(tokens.length, maxNameLength); length > 0; length--) {
    for (let start = 0; start <= tokens.length - length; start++) {
      const code = namedRegions.get(tokens.slice(start, start + length).join(" "));
      if (code) return { code, label: name };
    }
  }
  // Standalone codes, bracketed codes and labels like DE-01 or FI2.
  // Ordinary words such as "in" and "at" should not become countries.
  const candidate = name.match(/(?:^\s*|[[(])([A-Z]{2})(?=$|\d|[\])\s|/#_-])/u)?.[1];
  return { code: candidate && hasFlag(candidate) ? candidate : null, label: name };
}
