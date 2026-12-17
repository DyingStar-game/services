// Small pieces of the mind editor: names, sliders.
import { useEffect, useState } from 'react';

// ─── Small pieces ────────────────────────────────────────────────────────────

export const clean = (s: string) =>
  s
    .toLowerCase()
    .normalize('NFD')
    .replace(/[̀-ͯ]/g, '')
    .replace(/[^a-z0-9_]/g, '_');

export function rename<T>(map: Record<string, T>, from: string, to: string): Record<string, T> {
  const out: Record<string, T> = {};
  for (const [k, v] of Object.entries(map)) out[k === from ? to : k] = v;
  return out;
}

export function NameField({ value, taken, onRename }: { value: string; taken: string[]; onRename: (n: string) => void }) {
  const [v, setV] = useState(value);
  useEffect(() => setV(value), [value]);
  const ok = v && v !== value && !taken.includes(v);
  return (
    <input
      className="name"
      value={v}
      onChange={(e) => setV(clean(e.target.value))}
      onBlur={() => (ok ? onRename(v) : setV(value))}
      onKeyDown={(e) => e.key === 'Enter' && (e.target as HTMLInputElement).blur()}
    />
  );
}

export function Slider(props: { label: string; value: number; min: number; max: number; step?: number; onChange: (v: number) => void; hint?: string }) {
  return (
    <label>
      <span className="slider-head">
        {props.label} <strong>{Number.isInteger(props.step ?? 1) ? props.value : props.value.toFixed(2)}</strong>
      </span>
      <input type="range" min={props.min} max={props.max} step={props.step ?? 1} value={props.value} onChange={(e) => props.onChange(Number(e.target.value))} />
      {props.hint && <small>{props.hint}</small>}
    </label>
  );
}
