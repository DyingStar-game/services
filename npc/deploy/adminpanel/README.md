# Adminpanel : ce qui attend l'ADR 0027

Le dépôt `adminpanel` a son propre mainteneur ; une ADR y est acceptée avant toute
implémentation. Ici, prêts à être proposés :

- `0027-npc-gateway-and-cluster-client.md` : l'ADR (statut Proposed), aussi posée dans
  `adminpanel/docs/adr/` (branche `feat/npc-llm-harness`, non commitée) ;
- `contracts-adr-0027.patch` : le réépinglage des contrats `npc` (identité, modération,
  jetons de gateway) et le nouveau contrat `npc-client` (horaires, entrepôts, tâches,
  journaux, configuration par PNJ), avec les schémas d'entrée du panel côté service
  (`npc/code.ts`). À appliquer à la racine d'`adminpanel` une fois l'ADR acceptée :

      git apply <services>/npc/deploy/adminpanel/contracts-adr-0027.patch

  Il casse le BFF et le SPA tant qu'ils ne sont pas adaptés (routes et vues de l'ADR) ;
  `npc-client/code.ts` reste à écrire.
