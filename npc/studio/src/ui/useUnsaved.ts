import { useCallback } from 'react';
import { t } from '../i18n';
import { useLeaveGuard } from '../router';
import { useDialogs } from './dialogs';

/** While an editor has unsaved changes, leaving it (a link, Back, its own button) asks first. */
export function useUnsavedGuard(dirty: boolean) {
  const dialogs = useDialogs();
  const ask = useCallback(
    () => dialogs.confirm({ title: t('editor.leaveTitle'), body: t('editor.leaveBody'), confirm: t('editor.leave'), danger: true }),
    [dialogs],
  );
  useLeaveGuard(dirty, ask);
}
