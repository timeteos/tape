# tape-core

## But

Contient les types métier et les concepts stables partagés par tout le workspace.

## Possède

- identifiants métier ;
- `Track`, `Tag`, `TrackSource` ;
- `Operation` ;
- concepts de merge.

## Interfaces publiques

- structs et enums purs ;
- aucune dépendance au réseau, à l'UI ou au backend de stockage.

## Ne doit pas faire

- accès disque ;
- requêtes réseau ;
- logique GPUI ;
- logique audio concrète.

