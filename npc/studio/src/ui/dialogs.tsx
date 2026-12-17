// The studio's dialogs: confirm, ask for a text, tell. In place of the browser's `confirm`,
// `prompt` and `alert`: styled like the studio, read by screen readers (`alertdialog`, its
// title and text), the keyboard kept inside, Escape to cancel, the focus given back after.
import { createContext, useCallback, useContext, useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { t } from '../i18n';

export type ConfirmOptions = {
  title: string;
  body?: ReactNode;
  /** The confirming button's words. */
  confirm: string;
  /** A destructive action: the button says so, and Cancel has the focus. */
  danger?: boolean;
  /** Typed back to confirm (an NPC's name before it is deleted for good). */
  typeToConfirm?: string;
};

export type PromptOptions = {
  title: string;
  body?: ReactNode;
  label: string;
  value?: string;
  confirm: string;
  /** Why the text cannot be taken, or `null`. */
  validate?: (value: string) => string | null;
};

type Request =
  | { kind: 'confirm'; options: ConfirmOptions; done: (ok: boolean) => void }
  | { kind: 'prompt'; options: PromptOptions; done: (value: string | null) => void }
  | { kind: 'alert'; options: { title: string; body?: ReactNode }; done: () => void };

export type Dialogs = {
  confirm: (o: ConfirmOptions) => Promise<boolean>;
  prompt: (o: PromptOptions) => Promise<string | null>;
  alert: (o: { title: string; body?: ReactNode }) => Promise<void>;
};

const Context = createContext<Dialogs | null>(null);

export function useDialogs(): Dialogs {
  const d = useContext(Context);
  if (!d) throw new Error('useDialogs outside <DialogProvider>');
  return d;
}

export function DialogProvider({ children }: { children: ReactNode }) {
  const [queue, setQueue] = useState<Request[]>([]);
  const push = useCallback((r: Request) => setQueue((q) => [...q, r]), []);
  const [dialogs] = useState<Dialogs>(() => ({
    confirm: (options) => new Promise((done) => push({ kind: 'confirm', options, done })),
    prompt: (options) => new Promise((done) => push({ kind: 'prompt', options, done })),
    alert: (options) => new Promise((done) => push({ kind: 'alert', options, done })),
  }));
  const current = queue[0];
  const close = () => setQueue((q) => q.slice(1));
  return (
    <Context.Provider value={dialogs}>
      {children}
      {current && <Modal key={queue.length} request={current} onClose={close} />}
    </Context.Provider>
  );
}

function Modal({ request, onClose }: { request: Request; onClose: () => void }) {
  const titleId = useId();
  const bodyId = useId();
  const box = useRef<HTMLDivElement>(null);
  const [value, setValue] = useState(request.kind === 'prompt' ? (request.options.value ?? '') : '');
  const [typed, setTyped] = useState('');

  const finish = (ok: boolean) => {
    if (request.kind === 'confirm') request.done(ok);
    else if (request.kind === 'prompt') request.done(ok ? value.trim() : null);
    else request.done();
    onClose();
  };

  // The focus goes in, and comes back where it was.
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    const first =
      box.current?.querySelector<HTMLElement>('input') ??
      box.current?.querySelector<HTMLElement>(request.kind === 'confirm' && request.options.danger ? '[data-cancel]' : '[data-ok]');
    first?.focus();
    return () => before?.focus?.();
  }, [request]);

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      finish(false);
    }
    if (e.key !== 'Tab' || !box.current) return;
    // The keyboard stays in the dialog.
    const all = [...box.current.querySelectorAll<HTMLElement>('button:not(:disabled), input')];
    if (!all.length) return;
    const [first, last] = [all[0], all[all.length - 1]];
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  };

  const o = request.options;
  const error = request.kind === 'prompt' ? (request.options.validate?.(value.trim()) ?? null) : null;
  const typeTo = request.kind === 'confirm' ? request.options.typeToConfirm : undefined;
  const blocked =
    (request.kind === 'prompt' && (!value.trim() || !!error)) || (typeTo !== undefined && typed.trim() !== typeTo);
  const okLabel = request.kind === 'alert' ? t('ui.ok') : (request.options as ConfirmOptions | PromptOptions).confirm;
  const danger = request.kind === 'confirm' && request.options.danger;

  return (
    <div className="overlay" onMouseDown={(e) => e.target === e.currentTarget && finish(false)}>
      <div
        ref={box}
        className="dialog"
        role={request.kind === 'prompt' ? 'dialog' : 'alertdialog'}
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={o.body ? bodyId : undefined}
        onKeyDown={onKeyDown}
      >
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (!blocked) finish(true);
          }}
        >
          <h2 id={titleId}>{o.title}</h2>
          {o.body && <div id={bodyId}>{o.body}</div>}
          {request.kind === 'prompt' && (
            <label>
              {request.options.label}
              <input value={value} onChange={(e) => setValue(e.target.value)} aria-invalid={!!error} />
              {value.trim() && error && (
                <small className="bad" role="alert">
                  {error}
                </small>
              )}
            </label>
          )}
          {typeTo !== undefined && (
            <label>
              {t('ui.typeToConfirm', { text: typeTo })}
              <input value={typed} onChange={(e) => setTyped(e.target.value)} autoComplete="off" />
            </label>
          )}
          <footer>
            {request.kind !== 'alert' && (
              <button type="button" data-cancel onClick={() => finish(false)}>
                {t('common.cancel')}
              </button>
            )}
            <button type="submit" data-ok className={danger ? 'danger-solid' : 'primary'} disabled={blocked}>
              {okLabel}
            </button>
          </footer>
        </form>
      </div>
    </div>
  );
}
