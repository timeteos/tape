# tape-replication

## But

Gérer la réplication entre appareils.

## Possède

- transport réseau entre catalog nodes ;
- échanges d'opérations ;
- déduplication et rattrapage ;
- futurs mécanismes de sync et d'ack.

## Interfaces publiques

- `ReplicationTransport`
- `Replicator`

## Dépendances

- `tape-core`
- `tape-protocol`

## Ne doit pas faire

- servir d'API locale entre UI et catalogue ;
- contenir le modèle métier principal.

