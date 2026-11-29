import { Handle, Position, type NodeProps } from '@xyflow/react';
import type { CardData, StartData } from './model';
import { t } from '../i18n';

/** The card of one line of the NPC's. */
export function LineCard({ data, selected }: NodeProps) {
  const { id, node, first, issues } = data as CardData;
  const brief = node.llm?.trim();
  return (
    <div className={`line-card ${selected ? 'sel' : ''} ${issues.length ? 'warn' : ''}`}>
      <Handle type="target" position={Position.Top} />
      <div className="title">
        {first && <span className="badge">{t('dialogue.start')}</span>}
        {id.replace(/_/g, ' ')}
        {node.end && <span className="badge end">{t('dialogue.end')}</span>}
      </div>
      {brief ? (
        <div className="text brief" title={t('dialogue.modelWordsInstructionNpc')}>
          ✎ {brief}
        </div>
      ) : (
        <div className="text">« {node.say || '…'} »</div>
      )}
      {issues.length > 0 && <div className="issue">⚠ {issues[0]}</div>}
      <Handle type="source" position={Position.Bottom} />
    </div>
  );
}

/** What opens the dialogue. */
export function StartCard({ data, selected }: NodeProps) {
  const { start } = data as StartData;
  const words = start.match?.length ? start.match.map((w) => t('dialogue.text', { w: w })).join(', ') : null;
  return (
    <div className={`start-card ${selected ? 'sel' : ''}`}>
      <div className="title">{t('dialogue.whenPlayer')}</div>
      <div className="text">{words ? t('dialogue.says', { words }) : start.intent ? start.intent : t('dialogue.specified')}</div>
      {start.once && <div className="muted small">{t('dialogue.oncePerPlayer')}</div>}
      <Handle type="source" position={Position.Bottom} />
    </div>
  );
}
