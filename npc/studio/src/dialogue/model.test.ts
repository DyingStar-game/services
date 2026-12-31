import { describe, expect, it } from 'vitest';
import { blank, check, clean, freshId, removeNode, renameNode, toFlow, START } from './model';

describe('a dialogue on the canvas', () => {
  it('draws a start, its lines and an arrow per answer', () => {
    const d = blank('accueil');
    d.nodes.accueil = { say: 'Bonjour', choices: [{ match: ['travail'], to: 'boulot' }], otherwise: { to: 'accueil' } };
    d.nodes.boulot = { say: 'Va voir le chef.', end: true };
    const { nodes, edges } = toFlow(d);
    expect(nodes.map((n) => n.id)).toEqual([START, 'accueil', 'boulot']);
    expect(edges.map((e) => [e.source, e.target, e.label])).toEqual([
      [START, 'accueil', 'le joueur commence'],
      ['accueil', 'boulot', '« travail »'],
      ['accueil', 'accueil', 'sinon'],
    ]);
  });

  it('tells in plain words what is wrong', () => {
    const d = blank('accueil');
    d.nodes.accueil = { say: '', choices: [{ to: 'nulle_part' }] };
    d.nodes.seule = { say: 'Personne ne vient ici', end: true };
    const texts = check(d).map((i) => i.text);
    expect(texts).toContain('Cette réplique est vide : écrivez ce que dit le PNJ.');
    expect(texts).toContain('Une réponse mène à une réplique qui n’existe plus.');
    expect(texts).toContain('Aucune réponse ne mène à cette réplique.');
    expect(check(blank('ok')).filter((i) => i.blocking)).toEqual([]);
    expect(check({ ...blank('a b') }).some((i) => i.blocking)).toBe(true);
  });

  it('warns of what stays silent without a language model', () => {
    const d = blank('a');
    d.nodes.accueil = { llm: 'Salue-le', choices: [{ intent: 'il part', to: 'fin' }] };
    d.nodes.fin = { llm: 'Dis au revoir', say: 'Salut.', end: true };
    const issues = check(d).filter((i) => /Sans modèle|sans modèle/.test(i.text));
    expect(issues.map((i) => [i.node, i.blocking])).toEqual([['accueil', false], ['accueil', false]]);
  });

  it('removes and renames a line everywhere', () => {
    const d = blank('a');
    d.nodes.accueil = { say: 'x', choices: [{ match: ['y'], to: 'suite' }] };
    d.nodes.suite = { say: 'z', end: true };
    expect(removeNode(d, 'suite').nodes.accueil.choices).toEqual([]);
    const r = renameNode(d, 'accueil', 'debut');
    expect(r.start.node).toBe('debut');
    expect(Object.keys(r.nodes)).toEqual(['debut', 'suite']);
    expect(freshId(d)).toBe('step_2');
    expect(clean({ ...d, nodes: { accueil: { say: ' x ', facts: [''], choices: [] } } }).nodes.accueil).toEqual({ say: 'x', facts: [] });
  });
});
