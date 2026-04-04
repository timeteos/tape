# tape-core

## But

Contient les types métier et les concepts stables partagés par tout le workspace.

## Possède

- identifiants métier ;
- `Track`, `TrackRegistration`, `Tag`, `TrackSource` ;
- `OpId`, `VersionVector`, `CatalogState` ;
- `Operation` ;
- OR-Set des tags et compteurs par device ;
- identité de contenu stable via `BlobId`.

## Interfaces publiques

- structs et enums purs ;
- logique de validation et d'application des opérations ;
- matérialisation d'un `CatalogSnapshot` depuis `CatalogState`.
- aucune dépendance au réseau, à l'UI ou au backend de stockage.

## Ne doit pas faire

- accès disque ;
- requêtes réseau ;
- logique GPUI ;
- logique audio concrète.
