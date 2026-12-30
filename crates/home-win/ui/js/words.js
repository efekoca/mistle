// The code is written in English. Every text people read goes through `tr`, which looks up its
// Turkish by the English. The host brings the Turkish texts and the language to start in.

const { language: first = "en", turkish = {} } = globalThis.mistleWords ?? {};
let language = first;

export const spoken = () => language;

/** Speaks `next` from now on. Returns whether that changed anything. */
export function speak(next) {
  if (next !== "en" && next !== "tr") return false;
  if (typeof document !== "undefined") document.documentElement.lang = next;
  const changed = next !== language;
  language = next;
  return changed;
}

/** Marks a text of a table that `tr` translates later, where it is shown. */
export const word = (english) => english;

/** `english` in the language the user chose, with `values` where it says `{0}`, `{1}` and so on. */
export function tr(english, ...values) {
  const text = language === "tr" ? turkish[english] ?? english : english;
  return text.replace(/\{(\d)(?::(\w+))?\}/g, (_, index, ending) =>
    ending ? inflected(String(values[index]), ending) : String(values[index])
  );
}

/** `text` in small letters, for a label inside a sentence. */
export const lower = (text) => text.toLocaleLowerCase(language);

/** A name with a Turkish ending that follows its last vowel, as in Kiri’nin and Pamuk’u. */
function inflected(name, ending) {
  const last = [...name.toLocaleLowerCase("tr").normalize("NFC")].filter((c) => /\p{L}/u.test(c));
  const vowels = { a: "ı", ı: "ı", â: "ı", e: "i", i: "i", î: "i", o: "u", u: "u", û: "u", ö: "ü", ü: "ü" };
  const vowel = vowels[last.findLast((c) => c in vowels)] ?? "i";
  const joined = last.at(-1) in vowels;
  return `${name}’` + { nin: `${joined ? "n" : ""}${vowel}n`, yi: `${joined ? "y" : ""}${vowel}` }[ending];
}
