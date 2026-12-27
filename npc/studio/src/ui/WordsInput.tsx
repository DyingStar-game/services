// A list of words or phrases typed in one field, separated by commas. What is typed stays as typed (a comma, a
// space at the end): only the list it makes is given to the editor.
import { useState } from 'react';

export const splitWords = (s: string) =>
  s
    .split(',')
    .map((w) => w.trim())
    .filter(Boolean);

export function WordsInput({ value, onChange, placeholder }: { value: string[]; onChange: (words: string[]) => void; placeholder?: string }) {
  const [typed, setTyped] = useState(value.join(', '));
  // Changed from elsewhere (undo, another line picked): the list is shown as it is.
  const same = splitWords(typed).join('\n') === value.join('\n');
  return (
    <input
      value={same ? typed : value.join(', ')}
      placeholder={placeholder}
      onChange={(e) => {
        setTyped(e.target.value);
        onChange(splitWords(e.target.value));
      }}
    />
  );
}
