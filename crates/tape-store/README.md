# tape-store

## But

Frontière de persistance locale.

Cette crate doit encapsuler le backend de stockage visé par le projet, sans laisser fuir ses détails vers les autres couches.

L'inspiration Hummingbird confirme qu'un lecteur de musique sérieux finit avec :
- un schéma relationnel explicite ;
- des migrations nombreuses ;
- des triggers/indexes ;
- parfois des checkpoints annexes pour le scan.

Tape ne doit pas copier son schéma, mais doit garder la même discipline de frontière.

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

État actuel :
- le store `libsql` est celui réellement utilisé par la CLI ;
- un store mémoire reste disponible pour les tests.

Découpage probable à terme :
- `journal`
- `projections`
- `replication_state`
- `blob_cache`
- `migrations`
- éventuellement `scan_checkpoint` si ce besoin n'est pas mieux couvert ailleurs.

Frontières à préserver :
- les migrations et choix SQL restent internes ;
- les projections matérialisées doivent pouvoir évoluer sans casser l'API de `CatalogStore` ;
- l'état local de scan et de cache ne doit pas contaminer le modèle répliqué.
