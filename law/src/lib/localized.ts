import type { LocalizedText } from '../db/schema/index.js';

/** A text in `language`, or in the first one it was written in. */
export const inLanguage = (text: LocalizedText, language: string): string =>
  text[language] ?? text.en ?? Object.values(text)[0] ?? '';
