# tape-catalog

## But

Moteur métier du catalogue musical répliqué.

## Possède

- application des opérations ;
- génération des opérations locales pour un `device_id` donné ;
- matérialisation de l'état courant ;
- requêtes de recherche et de navigation ;
- logique de tags et de merge.
- projection locale pour le player ;
- prise en compte de la présence locale d'un blob dans le `store`.

## Interfaces publiques

- `CatalogEngine`
- API async orientée opérations et requêtes
- dépend d'un `CatalogStore` pour la persistance
- méthodes de commande locales : `register_track(TrackRegistration)`, `register_tag`, `add_tag_to_track`, `remove_tag_from_track`, `record_listen`, etc.
- lecture : `snapshot`, `search_tracks`, `tracks_with_tag`, `track`, `tag`, `playback_view`

## Dépendances

- `tape-core`
- `tape-store`

## Ne doit pas faire

- transport réseau ;
- rendu UI ;
- sortie audio.
