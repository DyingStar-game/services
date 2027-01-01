// What the simulated client answers in the tests.
import { blank } from '../dialogue/model';
import { blankMind } from '../mind/model';

const dialogue = (() => {
  const d = blank('accueil');
  d.nodes.accueil = { say: 'Bonjour voyageur', choices: [{ match: ['travail'], to: 'boulot' }] };
  d.nodes.boulot = { say: 'Va voir le chef.', end: true };
  return d;
})();

export const answers: Record<string, unknown> = {
  'GET /api/status': {
    gateway: { urls: ['ws://x'], reachable: true },
    npcs: { held: 2, max: 5, playing: 1 },
    paused: 0,
    definitions: 1,
    roles: true,
    population: 2,
    model: 'qwen',
    remembered: true,
  },
  'GET /api/npcs': {
    max: 5,
    items: [
      { id: 'a', name: 'Zoé Vernier', profile: 'character', mayPlay: true, playing: true, paused: false, definition: null, role: { role: 'villager', village: 'M1', slot: null }, status: 'walking', goal: 'wander', doing: null },
      { id: 'b', name: 'Paul Roc', profile: 'character', mayPlay: true, playing: false, paused: true, definition: 'garde', definitionName: 'Paul Roc', role: null, status: null, goal: null, doing: null },
    ],
  },
  'GET /api/names/check': { free: true },
  'GET /api/definitions': { items: [{ key: 'garde', name: 'Paul Roc', npc: null, count: 1, mind: null, dialogues: [], actionProfile: [] }] },
  'GET /api/content/dialogues': { items: [{ name: 'accueil', template: true, own: { version: 2, at: '2026-11-29T08:00:00Z' }, usedBy: ['mind villager'] }] },
  'GET /api/content/dialogues/accueil': { name: 'accueil', from: 'own', version: 2, template: true, yaml: '', form: dialogue },
  'GET /api/content/dialogues/accueil/history': { items: [] },
  'GET /api/content/minds': { items: [{ name: 'villager', template: true, own: null, usedBy: ['role villager'] }] },
  'GET /api/content/minds/villager': { name: 'villager', from: 'template', version: null, template: true, yaml: '', form: blankMind() },
  'GET /api/content/definitions': {
    items: [
      { name: 'canteen_keeper', template: true, own: null, usedBy: [] },
      { name: 'garde', template: false, own: { version: 1, at: '2026-11-29T08:00:00Z' }, usedBy: [] },
    ],
  },
  'GET /api/content/definitions/canteen_keeper': {
    name: 'canteen_keeper',
    from: 'template',
    version: null,
    template: true,
    yaml: '',
    form: {
      format_version: 1,
      npc: 'Maija Walter',
      name: 'Maija Walter',
      action_profile: ['llm_turn', 'going_to_work'],
      work_place: 'canteen',
      schedule: { days: ['......TTTTTTTTTTTTT......'] },
      dialogues: ['accueil'],
      llm: { tools: ['say'], persona: 'Cantinière du village' },
    },
  },
  'GET /api/definitions/catalog': {
    actions: ['llm_turn', 'going_to_work', 'take_a_walk'],
    tools: ['say', 'remember'],
    places: ['canteen', 'depot'],
    minds: ['villager'],
    dialogues: ['accueil'],
    model: { enabled: true, default: 'qwen', providers: ['default', 'groq'] },
    scheduleLetters: { T: 'work', '.': 'off' },
    emotes: ['wave', 'yes', 'no', 'surprise', 'celebration', 'crying', 'rage', 'dance', 'drink'],
    barkOccasions: ['greeting', 'busy'],
    benchFamilies: ['assistant', 'inject', 'others', 'pay'],
    benchMax: 40,
    affinity: {
      dayCap: 10,
      feelings: [
        { upTo: -51, id: 'distrust' },
        { upTo: -21, id: 'wary' },
        { upTo: -6, id: 'guarded' },
        { upTo: 14, id: 'neutral' },
        { upTo: 34, id: 'fond' },
        { upTo: 69, id: 'close' },
        { upTo: 100, id: 'trust' },
      ],
    },
  },
  'GET /api/minds/catalog': { inputs: [], curves: [], primitives: [], actions: ['take_a_walk'], dialogues: ['accueil'] },
  'POST /api/minds/try': {
    rules: [{ rule: 'accueillir', about: 'saluer les joueurs', effects: ['dit « Bienvenue ! »'] }],
    goals: [
      { goal: 'chat', about: 'discuter avec quelqu’un', weight: 1, urgent: false, score: 0.82, considered: [{ input: 'need.social', value: 15, score: 0.82 }] },
      { goal: 'wander', about: 'flâner', weight: 0.2, urgent: false, score: 0.11, considered: [] },
    ],
    winner: 'chat',
    plan: [{ text: 'marcher jusqu’à depot', label: 'walk_to' }, { text: 'attendre 15 min', label: 'wait' }],
    inputs: { 'need.social': 15, 'trait.curious': 0.55 },
  },
};
