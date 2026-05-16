# tape-core

## But

Contient les types métier et les concepts stables partagés par tout le workspace.

Cette crate doit être la partie la plus difficile à déplacer plus tard. Elle doit donc rester petite, pure et très stable.

## Possède

- identifiants métier ;
- `Track`, `TrackRegistration`, `Tag`, `TrackSource`, `Album`, `Artist` ;
- `OpId`, `VersionVector`, `CatalogState` ;
- `Operation` ;
- filtres/requêtes de lecture (`TrackFilter`, `TrackQuery`, `AlbumGroupQuery`, `TagQuery`, etc.) ;
- tracklist applicative paresseuse, dont l'ordre shuffle repose sur une permutation Feistel ;
- OR-Set des tags et compteurs d'écoute par device ;
- identité de contenu stable via `BlobId`.

État actuel :
- cette crate porte déjà le modèle convergent réellement utilisé par le catalogue, la réplication, l'import et le player.
- les opérations tags synchronisées existent déjà : `RegisterTag`, `AddTagToTrack`, `RemoveTagFromTrack`, `RenameTag`, `MergeTags`.
- les filtres de piste supportent déjà `HasTag`, `HasAnyTag` et `HasAllTags`; l'interaction UI autour de ces filtres reste à construire dans `tape-app` / les adaptateurs UI.

## Interfaces publiques

- structs et enums purs ;
- logique de validation et d'application des opérations ;
- matérialisation d'un `CatalogSnapshot` depuis `CatalogState` ;
- construction de requêtes/filtres stables consommés par `tape-catalog`.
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
