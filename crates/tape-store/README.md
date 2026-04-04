# tape-store

## But

Frontière de persistance locale.

Cette crate doit encapsuler le backend de stockage visé par le projet, sans laisser fuir ses détails vers les autres couches.

## Possède

- journal d'opérations ;
- état matérialisé du catalogue ;
- présence locale des blobs ;
- métadonnées de réplication ;
- migrations versionnées ;
- reconstruction de l'état depuis le journal.

## Interfaces publiques

- `CatalogStore`
- `BlobStore`
- `LibsqlStoreConfig`
- `LibsqlStore`
- `InMemoryStore`
- `PeerReplicationState`
- `BlobCacheEntry`
- `BlobCacheStatus`

## Notes

- l'intention du projet est de viser l'écosystème Turso ;
- le reste du code ne doit pas dépendre directement d'une API SQL concrète ;
- `CatalogStore` est la frontière transactionnelle : il persiste ensemble une opération déjà validée et le `CatalogState` résultant ;
- `rebuild_state_from_journal` est l'outil de vérité pour vérifier la cohérence entre journal et vues matérialisées ;
- `LibsqlStore` gère pour l'instant trois migrations : journal + état matérialisé, état de réplication, puis cache local des blobs.
