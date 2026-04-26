# tape-catalog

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
- ingestion d'une base distante pour le setup initial d'un nouvel appareil (ingest_database) ;

Concrètement, cette crate doit rester proche d'un "service applicatif du catalogue", pas d'un "ORM", pas d'un "transport", et pas d'une "UI model layer".

## Interfaces publiques

- `Catalog`
- API async orientée opérations et requêtes
- méthodes de commande locales : `register_track(TrackRegistration)`, `register_tag`, `add_tag_to_track`, `remove_tag_from_track`, `record_listen`, etc.
- lecture : `tracks`, `search_tracks`, `tracks_with_tag`, `track`, `tag`, `playback_view`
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

Il ne doit pas absorber :
- le scan de dossiers ;
- le protocole réseau ;
- la file de transferts de blobs ;
- les settings UI.

## TODO

- Ajouter des projections plus riches pour la UI : regroupements par artiste, album, tags et vues "downloadable/offline".
- Définir plus finement les politiques de merge des champs éditables au-delà du seul titre.
- Exposer une vraie politique de sélection locale "tracks to download" sans faire dépendre le modèle métier d'un appareil précis.
- Préparer les hooks nécessaires à l'enrichissement automatique sans écraser silencieusement les éditions manuelles.
- Exposer l'état utile aux autres couches pour remplacer progressivement les conventions temporaires du CLI, notamment autour du téléchargement et du suivi de réplication.
- La méthode ingest_database permet maintenant le bootstrap initial d'un nouvel appareil par transfert direct du fichier .db, sans passer par le journal d'opérations.
- Garder séparés le modèle synchronisé et les préoccupations locales de wakeup/transport : le catalogue doit savoir quoi synchroniser, pas comment réveiller un pair.

## Ne doit pas faire

- transport réseau ;
- rendu UI ;
- sortie audio.
