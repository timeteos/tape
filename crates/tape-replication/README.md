# tape-replication

## But

Gérer la réplication entre appareils.

Cette crate orchestre le transport et les échanges, mais ne décide pas de la sémantique métier. Le merge reste dans `tape-core` / `tape-catalog`.

## Possède

- transport réseau entre catalog nodes ;
- handshake `hello` ;
- `push` / `pull` bidirectionnels ;
- téléchargement de blob à la demande ;
- déduplication par `op_id` et rattrapage ;
- persistance de l'état de pair dans `tape-store` ;
- serveur TCP JSON simple pour la phase 6.

Le protocole actuel est volontairement conservateur :
- journal d'opérations comme source de vérité ;
- transport requête/réponse simple ;
- téléchargement explicite des blobs ;
- pas encore de `pub/sub` ni de réveil temps réel.

## Interfaces publiques

- `ReplicationTransport`
- `Replicator`
- `TcpJsonTransport`
- `serve_tcp_listener`

Découpage interne visé :
- `handshake`
- `sync`
- `blob_transfer`
- `peer_state`
- `wakeup`

Le repo d'inspiration rappelle aussi qu'il faut distinguer clairement les contrôleurs système locaux de la vraie réplication réseau. Ici, seule la communication inter-appareils doit vivre.

TODO :
- ajouter un mécanisme de réveil léger entre pairs pour éviter le polling permanent ;
- ajouter une vraie file de téléchargement locale avec reprise, priorités et état détaillé ;
- tester la convergence et les partitions avec `turmoil`.
- remplacer le serveur TCP JSON actuel par un transport mieux cadré quand le protocole se stabilisera.

État actuel :
- la réplication des opérations fonctionne ;
- le téléchargement explicite de blobs fonctionne ;
- `sync watch` reste basé sur polling.

## Dépendances

- `tape-core`
- `tape-protocol`

## Ne doit pas faire

- servir d'API locale entre UI et catalogue ;
- contenir le modèle métier principal.
