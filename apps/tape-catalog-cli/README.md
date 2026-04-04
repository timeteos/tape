# tape-catalog-cli

## But

Outil séparé du binaire final.

Il sert à tester et administrer le catalogue, le stockage et la réplication avant l'arrivée de la UI.

Il doit rester assez scriptable pour servir aussi de banc d'essai d'architecture.

Le repo d'inspiration rappelle qu'un bon outil de debug fait gagner du temps s'il expose clairement :
- les commandes ;
- les états intermédiaires ;
- les événements de fond ;
- les limites connues du système.

## Interfaces

- commandes manuelles de debug et d'administration ;
- scénarios de test manuels ;
- import et inspection du catalogue.

Commandes actuellement exposées :
- `import <path>`
- `search <query>`
- `show track <track_id>`
- `show ops`
- `tag add <track_id> <tag_id> [--name <name>]`
- `tag remove <track_id> <tag_id>`
- `tag rename <tag_id> <new_name>`
- `player resolve <track_id>`
- `player script <track_id> --steps <script>`
- `download tagged --peer <addr> --tag <tag_id>`
- `sync status`
- `sync run --peer <addr>`
- `sync serve --listen <addr>`
- `sync watch --peer <addr> [--interval-secs <n>]`

État actuel :
- le CLI peut déclencher une vraie lecture audio locale via `player script` ;
- il utilise le backend audio réel par défaut ;
- `TAPE_PLAYBACK_BACKEND=dummy` force le backend muet pour les tests et les environnements sans sortie audio.

## Dépendances

- `tape-catalog`
- `tape-import`
- `tape-playback`
- `tape-replication`
- `tape-store`

## Non-objectifs

- ne pas devenir l'interface principale du produit ;
- ne pas réimplémenter le moteur métier ;
- ne pas masquer les limites actuelles du protocole.
