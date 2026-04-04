# tape-replication

## But

Gérer la réplication entre appareils.

## Possède

- transport réseau entre catalog nodes ;
- handshake `hello` ;
- `push` / `pull` bidirectionnels ;
- téléchargement de blob à la demande ;
- déduplication par `op_id` et rattrapage ;
- persistance de l'état de pair dans `tape-store` ;
- serveur TCP JSON simple pour la phase 6.

## Interfaces publiques

- `ReplicationTransport`
- `Replicator`
- `TcpJsonTransport`
- `serve_tcp_listener`

## Dépendances

- `tape-core`
- `tape-protocol`

## Ne doit pas faire

- servir d'API locale entre UI et catalogue ;
- contenir le modèle métier principal.
