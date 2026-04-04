# tape-store

## But

Frontière de persistance locale.

Cette crate doit encapsuler le backend de stockage visé par le projet, sans laisser fuir ses détails vers les autres couches.

## Possède

- journal d'opérations ;
- vues matérialisées du catalogue ;
- présence locale des blobs ;
- métadonnées de réplication.

## Interfaces publiques

- `OperationStore`
- `MaterializedCatalogStore`
- `BlobStore`

## Notes

- l'intention du projet est de viser l'écosystème Turso ;
- le reste du code ne doit pas dépendre directement d'une API SQL concrète.

