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
        {first && <span className="badge">{t('début')}</span>}
        {id.replace(/_/g, ' ')}
        {node.end && <span className="badge end">{t('fin')}</span>}
      </div>
      {brief ? (
        <div className="text brief" title={t('Le modèle formule cette consigne avec la voix du PNJ')}>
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
  const words = start.match?.length ? start.match.map((w) => t('« {w} »', { w: w })).join(', ') : null;
  return (
    <div className={`start-card ${selected ? 'sel' : ''}`}>
      <div className="title">{t('Quand le joueur…')}</div>
      <div className="text">{words ? t('dit {words}', { words }) : start.intent ? start.intent : t('à préciser')}</div>
      {start.once && <div className="muted small">{t('une seule fois par joueur')}</div>}
      <Handle type="source" position={Position.Bottom} />
    </div>
  );
}
