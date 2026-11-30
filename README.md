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


## TODO

## TODO UI proche

- Home doit éviter de répéter les mêmes éléments dans différentes sections

## TODO mobile

- Communiquer entre Rust et JS par JSI plutôt que par sérialisation JSON (low).

## TODO

- Rendre les noms de bibliothèque et d'appareil éditables.
- Construire les binaires en CI et ajouter un script d'installation.
- Évaluer le casting ChromeCast plus tard.
