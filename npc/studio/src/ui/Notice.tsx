// A message after an action: read aloud (a problem at once, `alert`; else politely,
// `status`), dismissed with its own button.
import { t } from '../i18n';

export type Message = { text: string; bad?: boolean } | null;

export function Notice({ message, onClose }: { message: Message; onClose: () => void }) {
  if (!message) return <div role="status" className="sr-only" />;
  return (
    <div className={`notice ${message.bad ? 'bad' : ''}`} role={message.bad ? 'alert' : 'status'}>
      <span>{message.text}</span>
      <button type="button" className="icon" aria-label={t('ui.dismiss')} onClick={onClose}>
        ×
      </button>
    </div>
  );
}
