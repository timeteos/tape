# Tape

Tape est un lecteur de musique personnel multi-plateforme, centré sur une bibliothèque locale que je possède réellement et que je peux synchroniser entre mes appareils.

Le problème à résoudre n'est pas le streaming grand public. Le but est plus simple et plus précis :
- importer mes fichiers audio une seule fois ;
- retrouver ma bibliothèque sur plusieurs appareils ;
- choisir quels morceaux télécharger sur chaque appareil ;
- garder une interface rapide, simple et propre.

## Histoire

J'ai commencé à écouter de la musique sur un vieil iPod de mon père. Un iPod shuffle de première génération, 512 Mo de capacité, soit environ 300 morceaux de l'époque. Pour choisir mes morceaux, je devais les synchroniser depuis l'iMac familial. J'avais ma propre playlist, que je mettais à jour au fur et à mesure de mes explorations de la bibliothèque centrale de l'ordinateur.

Avec les années, mes appareils ont changé, jusqu'à mon premier téléphone. Un Samsung Galaxy Trend Lite, CPU monocœur horrible, 512 Mo de RAM, une purge. Pour continuer à synchroniser ma musique, je suis passé à Google Play Music. Le service était génial : possibilité d'uploader nos propres fichiers audio, et Google nous offrait l'hébergement et donc la possibilité de les retrouver sur tous nos appareils.

Les années passent. Google Play Music décède. J'ai un iPhone, j'utilise à nouveau iTunes pour synchroniser ma musique. J'utilise Linux sur mon ordinateur, je dois donc encore attendre de retrouver l'iMac familial pour ajouter des musiques sur mon téléphone. De plus, iTunes est une daube sans nom pour la synchronisation, tout marche mal et semble mal fichu : on sent bien que ne pas payer Apple Music fait de moi un citoyen de seconde zone.

## Produit

Tape repose sur quelques principes simples :
- la bibliothèque appartient à l'utilisateur ;
- les métadonnées se synchronisent entre les appareils ;
- les fichiers audio peuvent être téléchargés de manière sélective selon les besoins de chaque appareil ;
- l'organisation de la musique repose uniquement sur des tags.

Il n'y a pas de notion de playlist comme objet métier distinct. Les playlists sont un sous-ensemble des tags.

Exemples de tags :
- `espada`
- `❤️ ;)`
- `^= positively happy`
- `download-phone`
- `♧ promenade au parc`
- `🥦brocolis`

**problème des tags** : si on introduit une relation d'ordre sur les morceaux dans un tag, impossible d'en avoir une sur une union/intersection de tags

## Architecture

Chaque appareil exécute un unique binaire final qui embarque trois composants :
- l'interface ;
- le player ;
- le catalog node.

Le `catalog node` est la couche qui maintient le catalogue musical local, applique les opérations métier, matérialise l'état courant et se réplique sur le réseau quand une connexion utile est disponible.

Le projet est organisé en workspace Rust.

Les décisions d'architecture sont consignées dans [`docs/decisions`](docs/decisions/README.md) : le journal d'opérations, le modèle de lecture SQL qui en est projeté et le protocole de réplication (les opérations, l'échange entre deux appareils, l'API côté app et côté réseau) sont dans [0001](docs/decisions/0001-operation-log-and-replication.md), et le découpage des crates dans [0002](docs/decisions/0002-crate-layout.md).

### Vue d'ensemble

```text
tape/
  Cargo.toml
  apps/
    desktop/         tape
    mobile/
      native/        tape-mobile
  crates/
    core/            tape-core
    app/             tape-app
    data/
      catalog/       tape-catalog
      catalog-model/ tape-catalog-model
      storage/       tape-storage
    media/
      import-export/ tape-import-export
      player/        tape-player
      tracklist/     tape-tracklist
    net/
      downloader/    tape-downloader
      network/       tape-network
      replication/   tape-replication
      transfer/      tape-transfer
    platform/
      device-name/   tape-device-name
      notifications/ tape-notifications
  tools/
    uniffi-bindgen/  tape-uniffi-bindgen
```

The Rust toolchain is pinned in `rust-toolchain.toml`; rustup installs it when
running Cargo. On Ubuntu, install the native build dependencies:

```sh
sudo apt-get install build-essential pkg-config libclang-dev libasound2-dev \
  libxkbcommon-dev libfontconfig-dev libwayland-dev libssl-dev libzstd-dev
cargo check --workspace --all-targets --locked
cargo test --workspace --locked
```

Only the Wayland backend is built: the desktop app does not run in an X11 session. GPUI and its platform backend are
pinned to the same Zed release revision.


### `apps/desktop`

Le binaire desktop final.

Il embarque :
- l'adaptateur UI `GPUI` ;
- le bootstrap desktop ;
- une instance de `TapeApp`.

Il n'y a pas de communication HTTP locale entre ces composants. Ils vivent dans un même process et communiquent par appels directs et flux d'événements internes.

État actuel :
- le binaire ouvre maintenant une vraie fenêtre native ;
- il utilise maintenant `GPUI` comme toolkit de rendu ;
- il sait ouvrir la base locale, importer des fichiers, lister les morceaux par pistes/albums/artistes, rechercher, afficher une tracklist applicative et piloter le player réel ;
- il synchronise la bibliothèque ouverte avec ses autres appareils (voir `tape-network` et `tape-replication`) ;
- il peut être lancé depuis la racine avec `cargo run tape`, ou avec des flags comme `cargo run tape --db ./device.db` (`--offline` pour ne pas synchroniser ; le port réseau est attribué par l'OS, donc plusieurs instances peuvent tourner sur la même machine).

### `tape-app`

Couche d'orchestration interne du binaire final. Elle assemble la UI, le player, le catalog node et le stockage.

État actuel :
- la crate ouvre la base de l'appareil et le catalogue local (Turso) ;
- elle instancie le `catalog` et le `player` ;
- elle expose des commandes UI non bloquantes, groupées par propriétaire (`AppCommand::Playback`, `Catalog`, `Files`, `Imports`, `Tags`, `Devices`, `Notifications`), et des subscriptions séparées par surface (`player`, `catalog`, `tracklist`, `search_palette`, `tags`, `track_tags`, `status`, `library_info`, `listening_stats`, `downloads`) ;
- elle prépare des view models dédiés pour les pistes, albums, artistes, la barre player et l'information de bibliothèque ;
- elle porte une tracklist applicative explicite, calculée depuis la vue courante au clic ;
- cette tracklist n'est plus entièrement envoyée à la UI ; seule une fenêtre utile de `500` entrées est projetée ;
- chaque piste indique où se trouve son fichier audio : `Local`, `Downloading`, `Failed`, `Remote` (sur un autre appareil) ou `Missing` ;
- elle expose les tags à la UI, permet de créer un tag et d'ajouter/retirer un tag sur une piste ;
- la position du player est un état (position, instant, en mouvement) que la UI affiche et repeint elle-même : rien ne tourne côté app pour la rafraîchir ;
- dette technique actuelle : le renommage des tags n'est pas encore branché dans la UI.

### `tape-catalog`

Le cœur métier de la bibliothèque musicale répliquée.

Cette couche :
- applique les opérations métier ;
- maintient le journal d'opérations ;
- matérialise l'état courant du catalogue ;
- expose recherche, filtrage et navigation ;
- persiste l'identité de bibliothèque, l'appareil local, le cache local des blobs et les projections de lecture dans la base Turso (voir [ADR 0001](docs/decisions/0001-operation-log-and-replication.md)) ;
- prépare les changements à répliquer.

Le terme `catalog` remplace ici `library`, trop ambigu en Rust, et `node`, trop centré sur le réseau. Le `node` est une instance embarquée de ce moteur de catalogue plus sa couche de réplication.

L'identité d'une piste importée repose sur son contenu, pas sur son chemin local. Les chemins observés sur un appareil vivent dans la table `storage` de la base de l'appareil (`tape-storage`, ADR 0003 et 0005), commune à toutes ses bibliothèques, et restent une préoccupation locale, distincte du journal métier répliqué.

### `tape-import-export`

Couche dédiée au scan récursif, à la lecture des métadonnées audio et à la préparation de copies normalisées des fichiers ([ADR 0006](docs/decisions/0006-importing-files.md)), sur desktop uniquement. Elle ne touche ni base de données ni réseau : l'app l'adapte à son trait `Importer` et écrit elle-même dans le catalogue.

Elle :
- parcourt les dossiers (`list`) ;
- ignore explicitement les fichiers non audio ;
- extrait les tags utiles ;
- écrit une copie normalisée de chaque fichier (son audio, sans ses métadonnées) et calcule son identifiant de contenu stable (`prepare`).

Cette séparation est volontaire : le catalogue reste le moteur métier répliqué, alors que l'import reste un adaptateur local vers le filesystem.

### `tape-tracklist` et `tape-player`

La lecture ([ADR 0007](docs/decisions/0007-playback.md)) :
- `tape-tracklist` est la file de lecture : ce qui joue, ce qui a joué, ce qui vient, en ordre ou mélangé ;
- `tape-player` pilote le lecteur de la plateforme à partir de cette file (`Playback`). Il ne donne au lecteur qu'une courte fenêtre de fichiers locaux, pour enchaîner les morceaux sans trou.

État actuel :
- le lecteur desktop (`symphonia` et `cpal`) et un lecteur simulé pour les tests existent ;
- `tape-app` donne à `Playback` les fichiers présents sur l'appareil : un morceau dont le fichier n'a pas été téléchargé n'est jamais joué ni mis en file ;
- `tape-app` enregistre les écoutes dans le catalogue ([ADR 0001](docs/decisions/0001-operation-log-and-replication.md), `RecordListen`) ;
- les lecteurs Android (Media3) et iOS (`AVQueuePlayer`) existent (`crates/media/player/android` et `ios`).

### UI desktop

La UI desktop sur `GPUI`, rangée dans `apps/desktop`.

État actuel :
- elle affiche les vues pistes, albums, détail album, artistes et détail artiste ;
- elle propose un onboarding vide avec création de bibliothèque puis import local ;
- elle affiche la recherche, les contrôles player, le panneau tracklist et le modal d'import ;
- elle affiche les tags, permet d'en créer depuis le panneau tags ou depuis une piste, et expose un menu de tags par piste.

### `tape-network` et `tape-replication`

La communication entre appareils, réécrite pour être testable sans réseau réel :
- `tape-network` définit le trait de transport et un réseau simulé (partitions, messages perdus ou dupliqués) ;
- `tape-replication` implémente l'échange du journal d'opérations (`tape.replication/7`), testé par simulation.

Avec la feature `lan`, `tape-network` fournit aussi le vrai réseau : TLS 1.3 sur TCP entre appareils appairés, et le pairing par un code de 12 caractères qui contient l'adresse de l'appareil, son port et un jeton ([ADR 0004](docs/decisions/0004-network-and-pairing.md)). L'app synchronise la bibliothèque ouverte avec ses autres appareils (au démarrage, toutes les 30 s et après chaque modification) ; sur desktop, « Join a library » à l'accueil et « Add a device » dans les infos de la bibliothèque. Les fichiers audio se téléchargent à la demande depuis les autres appareils (un morceau, un album, un tag ou toute la bibliothèque), avec vérification de l'empreinte ([ADR 0005](docs/decisions/0005-downloads.md)) : `tape-transfer` fait le téléchargement et `tape-downloader` est le téléchargeur de la plateforme ; sur desktop, la section « Files » des infos de la bibliothèque télécharge toute la bibliothèque.


## TODO

- Raffiner la base `GPUI` actuelle : input texte plus complet, modaux plus riches, virtualisation de listes si nécessaire, et surfaces additionnelles pour import/tags/sync/download.
- Déclencher la synchronisation par un mécanisme de réveil entre appareils (`notify/wakeup + pull`) au-dessus de `tape-replication`, plutôt que par polling.
- Ajouter une vraie file de transferts de blobs : priorités, reprise après interruption, limite de bande passante, état détaillé par téléchargement.
- Évaluer explicitement les crates externes suivantes pour les prochaines phases :
  - surveillance filesystem : `notify`
  - checkpoints binaires légers hors base si nécessaire : `postcard`


## TODO UI proche

- Nettoyer l'onboarding visuellement.
- Vérifier les coins de fenêtre et le blocage des clics quand un modal est ouvert.
- Rendre les champs texte réellement sélectionnables.
- Remplacer le placeholder settings par une surface utile.
- themes

## TODO mobile

- Construire une vraie UI : l'actuelle sert surtout à tester.
- Édition des tags.
- Communiquer entre Rust et JS par JSI plutôt que par sérialisation JSON (low).

## TODO

- Tags : renommage depuis la UI.
- ajouter un champ `file_size` pour chaque morceaux, et ainsi pouvoir indiquer à l'utilisateur le total téléchargé
- Rendre les noms de bibliothèque et d'appareil éditables.
- Donner une progression réelle aux imports, transferts `.db`, téléchargements de pistes et téléchargements de pochettes.
- Ajouter les contrôles média système côté desktop.
- Construire les binaires en CI et ajouter un script d'installation.
- Évaluer le casting AirPlay/ChromeCast plus tard.
