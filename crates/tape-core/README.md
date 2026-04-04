# tape-core

## But

Contient les types métier et les concepts stables partagés par tout le workspace.

Cette crate doit être la partie la plus difficile à déplacer plus tard. Elle doit donc rester petite, pure et très stable.

## Possède

- identifiants métier ;
- `Track`, `TrackRegistration`, `Tag`, `TrackSource` ;
- `OpId`, `VersionVector`, `CatalogState` ;
- `Operation` ;
- OR-Set des tags et compteurs par device ;
- identité de contenu stable via `BlobId`.

État actuel :
- cette crate porte déjà le modèle convergent réellement utilisé par le catalogue, la réplication, l'import et le player.

## Interfaces publiques

- structs et enums purs ;
- logique de validation et d'application des opérations ;
- matérialisation d'un `CatalogSnapshot` depuis `CatalogState`.
- aucune dépendance au réseau, à l'UI ou au backend de stockage.

## Évolution probable

L'inspiration Hummingbird montre qu'un lecteur de musique finit souvent par intégrer :
- dates et précision de date ;
- ReplayGain ;
- lyrics ;
- distinctions album artist / track artist ;
- images/covers plus riches ;
- états de lecture plus détaillés.

Ces champs ne doivent entrer ici que lorsqu'ils deviennent réellement des faits métier synchronisés, pas simplement des détails d'implémentation locale.

## Ne doit pas faire

- accès disque ;
- requêtes réseau ;
- logique GPUI ;
- logique audio concrète.
