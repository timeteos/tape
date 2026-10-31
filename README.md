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

Les décisions d'architecture sont consignées dans [`docs/decisions`](docs/decisions/README.md) : la base SQL comme modèle de lecture projeté depuis le journal d'opérations ([0001](docs/decisions/0001-sql-tables-are-the-read-model.md)) et le découpage des crates ([0002](docs/decisions/0002-crate-layout.md)).

### Vue d'ensemble

```text
tape/
  Cargo.toml
  apps/
    desktop/
    mobile/
  crates/
    core/            tape-core
    app/             tape-app
    mobile-bridge/   tape-mobile-bridge
    data/
      catalog/       tape-catalog
      storage/       tape-storage
    media/
      import/        tape-import
      playback/      tape-playback
    net/
      network/       tape-network
      replication/   tape-replication
      legacy/        tape-net-legacy
      protocol/      tape-protocol
```

The Rust toolchain is pinned in `rust-toolchain.toml`; rustup installs it when
running Cargo. On Ubuntu, install the native build dependencies:

```sh
sudo apt-get install build-essential pkg-config libclang-dev libasound2-dev \
  libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libfontconfig-dev \
  libwayland-dev libssl-dev libzstd-dev
cargo check --workspace --all-targets --locked
cargo test --workspace --locked
```

Both Wayland and X11 backends are enabled. GPUI and its platform backend are
pinned to the same Zed release revision. See [DEPENDENCY_UPGRADES.md](DEPENDENCY_UPGRADES.md)
for the upgrade audit, remaining migrations, and validation details.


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
- il expose le setup initial d'un nouvel appareil par découverte mDNS, pairing court et transfert direct du fichier `.db` du main node ;
- il peut être lancé depuis la racine avec `cargo run tape`, ou avec des flags comme `cargo run tape --device_id desktop --db ./catalog.db`.

### `tape-app`

Couche d'orchestration interne du binaire final. Elle assemble la UI, le player, le catalog node, le stockage et la réplication.

État actuel :
- la crate ouvre maintenant le catalogue local `libsql` ;
- elle instancie le `catalog` et le `player` ;
- elle expose maintenant des commandes UI non bloquantes et des subscriptions séparées par surface (`player`, `library`, `tracklist`, `search`, `tags`, `status`, `replication`, `library_info`) ;
- elle prépare des view models dédiés pour les pistes, albums, artistes, la barre player, la réplication et l'information de bibliothèque ;
- elle porte maintenant une tracklist applicative explicite, calculée depuis la vue courante au clic ;
- cette tracklist n'est plus entièrement envoyée à la UI ; seule une fenêtre utile de `64` entrées est projetée ;
- elle sait télécharger des pistes et albums depuis le main node pairé, avec statut local `Downloaded` / `Downloading` / `Download` ;
- elle restaure les pairs connus depuis le catalogue et peut lancer le téléchargement de pochettes d'album manquantes en arrière-plan ;
- elle expose les tags à la UI, permet de créer un tag et d'ajouter/retirer un tag sur une piste ;
- le suivi de position player y est actuellement rafraîchi toutes les `500ms` ;
- dette technique actuelle : le filtrage/renommage des tags et le téléchargement par tag ne sont pas encore branchés dans la UI.

### `tape-catalog`

Le cœur métier de la bibliothèque musicale répliquée.

Cette couche :
- applique les opérations métier ;
- maintient le journal d'opérations ;
- matérialise l'état courant du catalogue ;
- expose recherche, filtrage et navigation ;
- persiste l'identité de bibliothèque, les appareils connus, les pairs, le cache local des blobs et les projections de lecture dans la base `libsql` ;
- prépare les changements à répliquer.

Le terme `catalog` remplace ici `library`, trop ambigu en Rust, et `node`, trop centré sur le réseau. Le `node` est une instance embarquée de ce moteur de catalogue plus sa couche de réplication.

L'identité d'une piste importée repose sur son contenu, pas sur son chemin local. Les chemins observés sur un appareil vivent dans le cache local des blobs (`blob_cache`) et restent une préoccupation locale, distincte du journal métier répliqué.

### `tape-import`

Couche dédiée au scan récursif, à la lecture des métadonnées audio et à l'ingestion locale dans le catalogue.

Elle :
- parcourt les dossiers ;
- ignore explicitement les fichiers non audio ;
- extrait les tags utiles ;
- calcule un identifiant de contenu stable ;
- détecte les doublons et les renommages locaux ;
- met à jour le cache local des blobs.

Cette séparation est volontaire : le catalogue reste le moteur métier répliqué, alors que l'import reste un adaptateur local vers le filesystem. Le repo `inspiration/hummingbird` confirme que cette frontière est saine : sa couche `library::scan` est déjà dissociée de la lecture temps réel et de la UI.

### `tape-playback`

Le player ne doit pas recevoir un morceau comme un gros bloc de bytes en mémoire. Il consomme une source audio résolue par le catalogue et le stockage.

Forme actuelle du modèle métier résolu par le catalogue :

```rust
pub struct Track {
    pub id: TrackId,
    pub blob_id: BlobId,
    pub title: String,
    pub album_id: Option<AlbumId>,
    pub album_title: Option<String>,
    pub artist_id: ArtistId,
    pub artist_name: String,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub release_year: Option<i32>,
    pub duration_seconds: Option<u32>,
    pub tags: Vec<TagId>,
    pub source: TrackSource,
    pub cover_art: Option<BlobId>,
    pub listen_count: u64,
    pub listening_seconds: u64,
}

pub enum TrackSource {
    LocalFile { path: PathBuf },
    CachedBlob { blob_id: BlobId },
    RemoteBlob { blob_id: BlobId, node: NodeId },
    Missing,
}
```

Le repo d'inspiration montre aussi qu'il faut séparer nettement :
- le décodage média ;
- le pipeline audio/ring buffers ;
- les devices de sortie ;
- les contrôleurs système ;
- la session de playback et la queue.

Pour Tape, cela veut dire que `tape-playback` devra probablement être découpé en sous-modules `session`, `queue`, `engine`, `devices`, `controllers`, et `events`, au lieu d'un gros bloc monolithique.

État actuel :
- une première session de playback existe ;
- elle gère queue, `play`, `pause`, `seek`, `skip`, `stop` ;
- elle publie des événements et un snapshot ;
- elle enregistre les opérations d'écoute dans le catalogue ;
- un backend audio natif minimal existe déjà via `rodio` ;
- un backend `dummy` existe aussi pour les tests et les environnements sans sortie audio ;
- l'étape suivante consistera à raffiner le moteur audio sans casser cette frontière.

### UI desktop

La UI desktop sur `GPUI`, rangée dans `apps/desktop`.

État actuel :
- elle affiche les vues pistes, albums, détail album, artistes et détail artiste ;
- elle propose un onboarding vide avec import local ou connexion à une bibliothèque existante ;
- elle affiche la recherche, les contrôles player, le panneau tracklist, les statuts de téléchargement et les modaux de pairing/import/download ;
- elle affiche les tags, permet d'en créer depuis le panneau tags ou depuis une piste, et expose un menu de tags par piste.

### `tape-net-legacy` (anciennement `tape-replication`)

La réplication n'intervient qu'entre appareils.

Elle synchronise :
- le journal d'opérations ;
- l'état de convergence ;
- les demandes et statuts de transfert ;
- les blobs audio explicites ;
- les pochettes d'album par piste ;
- le fichier `.db` complet pour le setup initial d'un nouvel appareil.

Elle ne sert pas d'interface locale entre la UI et le catalog node.

Le protocole actuel est volontairement simple. À terme, la couche devra probablement distinguer :
- signal de réveil / notification ;
- synchronisation métier par journal d'opérations ;
- transfert de blobs ;
- politique locale de téléchargement.


## TODO

- Raffiner la base `GPUI` actuelle : input texte plus complet, modaux plus riches, virtualisation de listes si nécessaire, et surfaces additionnelles pour import/tags/sync/download.
- Enrichir la référence de vue envoyée à `tape-app` quand les vrais filtres tags arriveront, pour que la dérivation de tracklist reste correcte même avec chargement partiel.
- Remplacer le polling de `sync watch` par un vrai mécanisme de réveil entre nœuds. Le bon modèle visé reste probablement `notify/wakeup + pull`, pas du push aveugle d'opérations.
- Remplacer le transport TCP JSON actuel par une couche mieux structurée dès que le protocole cesse d'être expérimental. Le format actuel est acceptable pour valider la réplication, pas comme point final.
- Ajouter une vraie file de transferts de blobs : priorités, reprise après interruption, limite de bande passante, état détaillé par téléchargement.
- Ajouter des tests réseau déterministes avec `turmoil` pour couvrir partitions, reconnexions, doublons et réordonnancement.
- Découper davantage le player actuel en couches plus nettes : décodage média, pipeline audio, devices de sortie, contrôleurs système, queue et session.
- Implémenter l'interaction tags dans `tape-app` et la UI desktop : liste des tags, sélection de filtres, création/renommage, ajout/retrait sur piste, puis intégration à la dérivation de tracklist.
- Évaluer explicitement les crates externes suivantes pour les prochaines phases :
  - décodage audio et backend plus fin : `symphonia`
  - sortie audio bas niveau si `rodio` devient trop limitant : `cpal`
  - resampling : `rubato`
  - surveillance filesystem : `notify`
  - checkpoints binaires légers hors base si nécessaire : `postcard`


## TODO sync
- rendre la synchronisation indépendante du protocole de connection (assume a Trait like .send(), .read() or .pull())

## TODO connection
- make connection it's own module that can send event to the app/UI to inform about connection status
- maybe it should handle downloads status too

## TODO UI proche

- Nettoyer l'onboarding visuellement.
- Vérifier les coins de fenêtre et le blocage des clics quand un modal est ouvert.
- Rendre les champs texte réellement sélectionnables.
- Remplacer le placeholder settings par une surface utile.
- themes

## TODO mobile
- travailler sur le controle dans la barre de notification + la rendre clickable
- édition des tags

## TODO

- Tags : renommage, filtres de bibliothèque et téléchargement par tag depuis la UI.
- ajouter un champ `file_size` pour chaque morceaux, et ainsi pouvoir indiquer à l'utilisateur le total téléchargé
- Rendre les noms de bibliothèque et d'appareil éditables.
- Donner une progression réelle aux imports, transferts `.db`, téléchargements de pistes et téléchargements de pochettes.
- Benchmarker les vues de données avec une bibliothèque volumineuse.
- Ajouter les contrôles média système côté desktop.
- Passer la recherche sur une vraie stratégie SQLite FTS.
- Construire les binaires en CI et ajouter un script d'installation.
- Évaluer le casting AirPlay/ChromeCast plus tard.
