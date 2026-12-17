// Tabs as a screen reader and a keyboard expect them: a tab list, the chosen one selected,
// arrows (Home, End) to move, each panel named by its tab.
import { useId, useRef, type ReactNode } from 'react';

export function Tabs<K extends string>(props: {
  label: string;
  tabs: [K, string][];
  value: K;
  onChange: (k: K) => void;
  className?: string;
  children: ReactNode;
}) {
  const id = useId();
  const list = useRef<HTMLDivElement>(null);
  const keys = props.tabs.map(([k]) => k);
  const move = (e: React.KeyboardEvent) => {
    const at = keys.indexOf(props.value);
    const to =
      e.key === 'ArrowRight' ? (at + 1) % keys.length
      : e.key === 'ArrowLeft' ? (at - 1 + keys.length) % keys.length
      : e.key === 'Home' ? 0
      : e.key === 'End' ? keys.length - 1
      : -1;
    if (to < 0) return;
    e.preventDefault();
    props.onChange(keys[to]);
    list.current?.querySelectorAll<HTMLElement>('[role=tab]')[to]?.focus();
  };
  return (
    <>
      <div ref={list} className={props.className ?? 'tabs'} role="tablist" aria-label={props.label} onKeyDown={move}>
        {props.tabs.map(([k, label]) => (
          <button
            key={k}
            id={`${id}-${k}`}
            role="tab"
            type="button"
            aria-selected={k === props.value}
            aria-controls={`${id}-panel`}
            tabIndex={k === props.value ? 0 : -1}
            className={k === props.value ? 'on' : ''}
            onClick={() => props.onChange(k)}
          >
            {label}
          </button>
        ))}
      </div>
      <div id={`${id}-panel`} role="tabpanel" aria-labelledby={`${id}-${props.value}`} tabIndex={0} className="tabpanel">
        {props.children}
      </div>
    </>
  );
}
