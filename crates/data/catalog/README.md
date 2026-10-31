# tape-catalog

> **Design decision:** the `operations` table is the replicated source of truth;
> the business tables are a read model projected from it, and the projection must
> not depend on the arrival order of concurrent operations. See
> [ADR 0001](../../../docs/decisions/0001-sql-tables-are-the-read-model.md).


## But

Moteur métier du catalogue musical répliqué.

Il constitue la frontière entre :
- le modèle synchronisé partagé entre appareils ;
- les adaptateurs locaux comme l'import, la réplication, le player et la UI.

## Possède

- application des opérations ;
- génération des opérations locales pour un `device_id` donné ;
- matérialisation de l'état courant ;
- requêtes de recherche et de navigation ;
- logique de tags et de merge ;
- projection locale pour le player ;
- prise en compte de la présence locale d'un blob dans les tables du catalogue ;
- persistance de l'identité de bibliothèque, de l'appareil local et des pairs connus ;
- projections albums/artistes et métadonnées de pochette ;
- ingestion d'une base distante pour le setup initial d'un nouvel appareil (ingest_database) ;

Concrètement, cette crate doit rester proche d'un "service applicatif du catalogue", pas d'un "ORM", pas d'un "transport", et pas d'une "UI model layer".

## Interfaces publiques

- `Catalog`
- API async orientée opérations et requêtes
- méthodes de commande locales : `register_track(TrackRegistration)`, `register_tag`, `add_tag_to_track`, `remove_tag_from_track`, `rename_tag`, `record_listen`, `record_listening_time`, `set_cover_art`, etc.
- lecture : `tracks`, `search_tracks`, `tracks_with_tag`, `track`, `tags`, `tag_usage`, `tag`, `albums`, `album_groups`, `artists`, `playback_view`
- identité/peers : `library_info`, `local_device_info`, `known_devices`, `known_peers`, `upsert_known_peer`
- accès : `db_path` — accès au chemin du fichier de base de données local
- intégration player : `resolved_playback_track` + implémentation de `PlaybackCatalog`
- bootstrap : `ingest_database(source_path)` — copie toutes les tables de projection (artists, albums, tags, tracks, track_tags) depuis un fichier `.db` source dans le catalogue courant, sans créer d'opérations. Utilisé pour le bootstrap initial d'un nouvel appareil.

Style d'interface visé :
- commandes explicites en entrée ;
- projections de lecture stables en sortie ;
- aucune exposition directe du journal brut au profit d'opérations métier validées.

## Dépendances

- `tape-core`
- `tape-playback`

## Découpage interne visé

Le repo `inspiration/hummingbird` confirme qu'il faut garder séparés :
- le scan / import ;
- le modèle stocké ;
- les projections de lecture ;
- la lecture audio ;
- les contrôleurs de l'OS.

Pour Tape, `tape-catalog` doit donc rester centré sur :
- les commandes métier ;
- les projections de lecture ;
- l'application du journal ;
- les décisions locales de visibilité/disponibilité.

État actuel :
- le catalogue sait déjà fournir une piste résolue pour le player ;
- il enregistre aussi les métriques d'écoute produites par `tape-playback`.
- les tags sont déjà des opérations synchronisées et des projections SQL (`tags`, `track_tags`) ;
- la projection `tags` porte maintenant un compteur local `last_used`, incrémenté à chaque ajout de tag à une piste, et `tag_usage` expose aussi le nombre de pistes par tag ;
- les requêtes peuvent filtrer par un tag, un ensemble "any" ou un ensemble "all" via `TrackFilter` ;
- la partie manquante pour la prochaine phase est l'intégration des filtres tags dans la vue bibliothèque/tracklist et les commandes UI de renommage.

Il ne doit pas absorber :
- le scan de dossiers ;
- le protocole réseau ;
- la file de transferts de blobs ;
- les settings UI.

## TODO

- Ajouter les projections/commandes nécessaires aux filtres composables, à la sélection active et à l'état de téléchargement par tag.
- Définir plus finement les politiques de merge des champs éditables au-delà du seul titre.
- Exposer une vraie politique de sélection locale "tracks to download" sans faire dépendre le modèle métier d'un appareil précis.
- Préparer les hooks nécessaires à l'enrichissement automatique sans écraser silencieusement les éditions manuelles.
- Exposer l'état utile aux autres couches pour remplacer progressivement les conventions temporaires du CLI, notamment autour du téléchargement et du suivi de réplication.
- Garder séparés le modèle synchronisé et les préoccupations locales de wakeup/transport : le catalogue doit savoir quoi synchroniser, pas comment réveiller un pair.
- switch to Turso, and use a Materialized View for usual requests (tracks for instance)
```sql
CREATE MATERIALIZED VIEW track_listing AS
SELECT
    t.id AS track_id,
    t.name AS track_name,

    t.album_id,
    al.name AS album_name,

    t.artist_id,
    ar.name AS artist_name
FROM track t
JOIN album al ON al.id = t.album_id
JOIN artist ar ON ar.id = t.artist_id;
```

## Ne doit pas faire

- transport réseau ;
- rendu UI ;
- sortie audio.
