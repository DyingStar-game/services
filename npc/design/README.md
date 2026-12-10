# Design data (not loaded)

The village design of the narrative (ADR `services/docs/adr/0002`–`0010`): mining and farm
villages with their trades, the food catalog, the supply chain, the generated rosters and
budgets (`scripts/village_gen.py`), and the rota families with meals and mandatory
activities.

None of it is loaded by the service nor by `npc-client`, nor shipped with the client: the
NPCs only do what the game has (walking, talking, the depot's work). When the game gains
a trade, a need or an activity, bring it into `config/` then (a need is YAML in a mind;
an activity of the schedule is a few lines of code, see `src/schedule.rs`).
