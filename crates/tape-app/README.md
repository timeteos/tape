# tape-app

## But

Couche d'orchestration interne du binaire final.

Elle relie UI, player, catalog node, réplication et stockage dans un seul process.

Le repo d'inspiration suggère aussi qu'il faudra probablement y faire converger :
- settings ;
- services d'intégration système ;
- bus d'événements internes ;
- tâches de fond locales.

## Possède

- composition des composants ;
- flux de commandes de haut niveau ;
- diffusion des événements applicatifs ;
- coordination des tâches de fond locales : sync watch, téléchargements, import incrémental, contrôleurs système.

État actuel :
- la crate ouvre maintenant le catalogue local `libsql` ;
- elle construit maintenant les services concrets dans `src/app.rs` à partir des traits exposés par
  les crates de sous-système (`tape-playback`, `tape-catalog`, `tape-replication`) ;
- elle publie maintenant des view models séparés par surface (`player`, `library`, `library_info`, `tracklist`, `search`, `tags`, `status`, `replication`) ;
- le snapshot racine `AppViewModel` n'est plus le transport par défaut ; il n'existe plus que comme composition à la demande via `TapeApp::view` ;
- `src/lib.rs` est maintenant un simple point d'entrée qui ré-exporte l'API publique ;
- le wiring shell / contrôleur / helpers est maintenant réparti en modules dédiés ;
- elle transforme les modèles métier en view models dédiés pour la liste et la barre player ;
- elle porte maintenant aussi une tracklist applicative explicite, distincte de la queue interne du player ;
- elle sait dériver cette tracklist depuis l'état de vue courant (`track_id` + groupement + recherche + tri) sans que la UI lui renvoie toute la requête de bibliothèque ;
- elle ne matérialise plus la tracklist complète dans l'état UI ; elle en projette seulement une fenêtre de `64` entrées à partir du morceau courant ;
- cette fenêtre est maintenant ancrée explicitement ; elle ne se recale sur le morceau courant que quand la UI demande un snap à l'ouverture du panneau ;
- en mode shuffle, l'ordre paresseux repose maintenant sur une permutation de type Feistel, pas sur un `Vec` mélangé complet ;
- elle reçoit des commandes UI non bloquantes et exécute les appels async en tâche de fond ;
- elle expose déjà les commandes applicatives de première tranche pour connecter une bibliothèque existante : démarrer/arrêter la découverte et soumettre une clé de pairing ;
- elle garde la découverte active dans une tâche contrôleur et transforme les événements `PeerFound` / `PeerLost` de `tape-replication` en `ReplicationViewModel` ;
- elle publie `LibraryInfoViewModel` pour le header et le modal d'information : nom, rôle main-node, taille locale, chemin DB et chemin fichiers ;
- le setup initial d'un nouvel appareil (via pairing) déclenche maintenant le téléchargement d'un snapshot SQLite du pair source, suivi de l'ingestion dans le catalogue local, au lieu d'un échange d'opérations ;
- l'ingestion du snapshot se fait dans `tape-catalog` via `ATTACH DATABASE ... AS incoming_catalog` puis `INSERT ... SELECT` dans la connexion SQLite du catalogue local ; cette forme est requise sur Android, où l'ancienne copie ligne-par-ligne depuis une seconde connexion libsql échouait avec `SQLite failure: disk I/O error` malgré des fichiers DB valides ;
- elle expose aussi les commandes applicatives prévues pour autoriser un nouveau device, synchroniser la metadata, télécharger des pistes distantes et rafraîchir l'état de réplication ;
- le téléchargement de pistes et d'albums est câblé via `download_track` / `download_tracks` : l'app exprime seulement les `TrackId`, et `tape-replication` choisit le pair source, vérifie sa disponibilité, marque les blobs `Downloading`, puis exécute le transfert ;
- les tags sont projetés dans `TagsViewModel`, chaque `TrackRowViewModel` porte ses `TagId`, et les commandes de création / ajout / retrait de tag sur une piste sont câblées ;
- elle déclenche un téléchargement en arrière-plan des pochettes d'album manquantes depuis le main node quand un pair disponible est connu ;
- l'état de connexion/pairing vit dans `ReplicationViewModel`, pas dans `LibraryViewModel` ni dans `tape-ui` ;
- elle continue de sonder player et catalogue en arrière-plan, mais ce polling a quitté `tape-ui` ;
- le suivi de position player est actuellement rafraîchi toutes les `500ms`.

## Interfaces publiques

- shell applicatif ;
- futurs services utilisés par la UI.

Interface actuelle concrète :
- `TapeAppConfig`
- `TapeApp::open(config)`
- `TapeApp::open_with_audio_backend(config, backend)`
- `TapeApp::view`
- `TapeApp::summary`
- `TapeApp::device_id`
- `TapeApp::db_path`
- `TapeApp::files_path`
- `TapeApp::player_view`
- `TapeApp::library_view`
- `TapeApp::tracklist_view`
- `TapeApp::search_view`
- `TapeApp::tags_view`
- `TapeApp::status_view`
- `TapeApp::replication_view`
- `TapeApp::library_info_view`
- `TapeApp::subscribe_player`
- `TapeApp::subscribe_library`
- `TapeApp::subscribe_tracklist`
- `TapeApp::subscribe_search`
- `TapeApp::subscribe_tags`
- `TapeApp::subscribe_status`
- `TapeApp::subscribe_replication`
- `TapeApp::subscribe_library_info`
- `TapeApp::set_search_query`
- `TapeApp::clear_search`
- `TapeApp::set_group_by`
- `TapeApp::toggle_sort`
- `TapeApp::toggle_album_sort`
- `TapeApp::view_album`
- `TapeApp::back_from_album`
- `TapeApp::view_artist`
- `TapeApp::back_from_artist`
- `TapeApp::select_track`
- `TapeApp::activate_track_from_view`
- `TapeApp::activate_tracklist_entry`
- `TapeApp::play_track`
- `TapeApp::toggle_playback`
- `TapeApp::snap_tracklist_to_current`
- `TapeApp::clear_tracklist`
- `TapeApp::previous_playback`
- `TapeApp::seek_playback`
- `TapeApp::skip_playback`
- `TapeApp::restart_current_track`
- `TapeApp::refresh_library`
- `TapeApp::start_library_discovery`
- `TapeApp::stop_library_discovery`
- `TapeApp::submit_pairing_code`
- `TapeApp::start_pairing_server`
- `TapeApp::cancel_pairing_server`
- `TapeApp::sync_library`
- `TapeApp::download_track`
- `TapeApp::download_tracks`
- `TapeApp::toggle_track_tag`
- `TapeApp::create_tag`
- `TapeApp::create_tag_for_track`
- `TapeApp::refresh_all_peer_statuses`
- `TapeApp::import_path`
- `AppViewModel`
- `LibraryViewModel`
- `LibraryData`
- `EmptyLibraryViewModel`
- `TrackRowViewModel`
- `AlbumViewModel`
- `ArtistViewModel`
- `ArtistDetailViewModel`
- `ArtistAlbumViewModel`
- `ArtistSectionViewModel`
- `TracklistViewModel`
- `TracklistEntryViewModel`
- `PlayerViewModel`
- `SearchBarViewModel`
- `TagsViewModel`
- `StatusViewModel`
- `LibraryInfoViewModel`
- `ReplicationViewModel`
- `ConnectLibraryViewModel`
- `AllowConnectViewModel`
- `PeerViewModel`
- `ReplicationTaskViewModel`

Découpage interne visé :
- `commands`
- `queries`
- `events`
- `settings`
- `services`
- `background_tasks`

Découpage interne actuel :
- `src/lib.rs` : point d'entrée et ré-exports publics ;
- `src/app.rs` : API publique synchrone utilisée par `tape-ui` ;
- `src/error.rs` : erreur applicative unifiée ;
- `src/library.rs` : types de requête / tri / groupement pour la bibliothèque ;
- `src/view_models/` : un fichier par view model publié ;
- `src/controllers/mod.rs` : bootstrap et boucle principale ;
- `src/controllers/commands.rs` : traitement des commandes UI et des événements player ;
- `src/controllers/refresh.rs` : rafraîchissement des projections depuis catalog/player ;
- `src/controllers/publish.rs` : construction et publication des surfaces UI ;
- `src/controllers/tracklist.rs` : glue applicative autour de la tracklist cœur ;
- `src/controllers/artwork.rs` : résolution / cache d'artworks ;
- `src/controllers/state.rs` : état projeté et invalidation par surface ;
- `src/controllers/util.rs` : helpers de tri, formatage et header library ;
- `src/tests.rs` : tests crate-level sur les projections et la publication.

Le repo d'inspiration suggère que cette crate portera probablement aussi :
- les bridges entre modèles UI et services internes ;
- les adaptateurs d'intégration OS qui ne doivent pas vivre dans `tape-ui` ;
- le wiring des watchers locaux et du moteur de réplication.

## Démarrage par plateforme

`tape-app` orchestre le catalogue, le contrôleur, les commandes et les view models. Les traits de
sous-système vivent dans leurs crates respectives, et `src/app.rs` assemble les implémentations
concrètes.

Sur desktop Ubuntu, `apps/tape/src/main.rs` :
- calcule le chemin de base du catalogue ;
- appelle `TapeApp::open` ;
- démarre ensuite `tape-ui`.

Sur Android, `apps/mobile/modules/tape-mobile-bridge` :
- résout les chemins app-private côté Kotlin ;
- appelle JNI `nativeOpen(deviceId, dbPath, filesPath, cachePath)` ;
- configure `TapeAppConfig` avec les chemins Android ;
- appelle `TapeApp::open_with_audio_backend` avec le backend audio Android ;
- ouvre le même `TapeApp`, qui assemble les services concrets dans `src/app.rs`.

Les branches `#[cfg(target_os = "...")]` doivent rester aux frontières de build ou dans les
modules d'intégration plateforme. Le coeur `tape-app` doit dépendre de traits injectés plutôt
que tester lui-même la plateforme courante.

## Ne doit pas faire

- définir le protocole réseau ;
- contenir le backend de stockage ;
- contenir le rendu UI concret.

TODO proche :
- remplacer le polling générique par des subscriptions plus ciblées quand les couches inférieures les exposeront mieux ;
- préparer les futures tâches locales de fond sans coupler la UI à `tokio`.

Dette technique actuelle :
- les tâches de fond player/catalog reposent encore sur des ticks périodiques ;
- la gestion d'erreur reste très plate ;
- la publication est maintenant découpée par surface, mais l'invalidation reste encore codée à la main dans le contrôleur ;
- la tracklist applicative n'est pas encore persistée ni synchronisée avec des futures vues `repeat`/`shuffle` plus riches ;
- la projection tracklist re-résout encore le scope depuis le catalogue à chaque rafraîchissement utile ;
- l'avance automatique au morceau suivant dépend encore du flux d'événements player actuel, pas d'une machine d'état dédiée.
- la découverte réseau réelle est câblée via mDNS ; le succès de pairing déclenche maintenant le téléchargement et l'ingestion du .db distant, mais la persistance du peer reste à affiner.
- les filtres tags ne sont pas encore intégrés à `LibraryViewQuery` ni à la dérivation de tracklist.
- les commandes de renommage et téléchargement par tag existent plus bas dans le domaine/catalogue, mais ne sont pas encore exposées comme interaction UI.
