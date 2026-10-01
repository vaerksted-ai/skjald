/** "da" -> "Dansk", "en" -> "English": a language in its own name, as the recording screen shows it. */
export function languageAutonym(code: string): string {
  let name = code;
  try {
    name = new Intl.DisplayNames([code], { type: 'language' }).of(code) ?? code;
  } catch {
    // An unknown code is shown as it is.
  }
  return name.charAt(0).toLocaleUpperCase(code) + name.slice(1);
}

/** "Dansk, English" for the "Hearing …" line; empty while nothing has been heard. */
export function heardLanguagesLabel(codes: string[]): string {
  return codes.map(languageAutonym).join(', ');
}
