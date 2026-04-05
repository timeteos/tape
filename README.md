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

## Architecture

Chaque appareil exécute un unique binaire final qui embarque trois composants :
- l'interface ;
- le player ;
- le catalog node.

Le `catalog node` est la couche qui maintient le catalogue musical local, applique les opérations métier, matérialise l'état courant et se réplique sur le réseau quand une connexion utile est disponible.

Le projet sera organisé en workspace Rust.

### Vue d'ensemble

```text
tape/
  Cargo.toml
  apps/
    tape/
    tape-catalog-cli/
  crates/
    tape-app/
    tape-catalog/
    tape-core/
    tape-import/
    tape-playback/
    tape-protocol/
    tape-replication/
    tape-store/
    tape-ui/
```

### `apps/tape`

Le binaire final par appareil.

Il embarque :
- la UI ;
- le player ;
- le catalog node ;
- la réplication réseau ;
- le stockage local.

Il n'y a pas de communication HTTP locale entre ces composants. Ils vivent dans un même process et communiquent par appels directs et flux d'événements internes.

État actuel :
- le binaire ouvre maintenant une vraie fenêtre native ;
- il utilise maintenant `GPUI` comme toolkit de rendu ;
- il sait ouvrir la base locale, lister les morceaux, ouvrir un modal de recherche et piloter `play/pause` sur le player réel.

### `apps/tape-catalog-cli`

Petit projet séparé, non inclus dans l'exécutable final.

Il sert à :
- importer des morceaux ;
- inspecter le catalogue ;
- manipuler les tags ;
- tester la persistance ;
- tester la réplication et les opérations métier avant l'UI.
- tester le player local sans UI, avec un backend audio réel par défaut.

### `tape-app`

Couche d'orchestration interne du binaire final. Elle assemble la UI, le player, le catalog node, le stockage et la réplication.

État actuel :
- la crate ouvre maintenant le store local ;
- elle instancie le `catalog` et le `player` ;
- elle expose maintenant des commandes UI non bloquantes et un snapshot applicatif observable ;
- elle prépare des view models dédiés pour la liste de morceaux et la barre player ;
- elle porte maintenant une tracklist applicative explicite, calculée depuis la vue courante au clic ;
- cette tracklist n'est plus entièrement envoyée à la UI ; seule une fenêtre utile de `64` entrées est projetée ;
- le suivi de position player y est actuellement rafraîchi toutes les `500ms` ;
- dette technique actuelle : cette surface doit encore être découpée et sortir d'un polling générique vers des subscriptions plus ciblées.

### `tape-catalog`

Le cœur métier de la bibliothèque musicale répliquée.

Cette couche :
- applique les opérations métier ;
- maintient le journal d'opérations ;
- matérialise l'état courant du catalogue ;
- expose recherche, filtrage et navigation ;
- prépare les changements à répliquer.

Le terme `catalog` remplace ici `library`, trop ambigu en Rust, et `node`, trop centré sur le réseau. Le `node` est une instance embarquée de ce moteur de catalogue plus sa couche de réplication.

L'identité d'une piste importée repose sur son contenu, pas sur son chemin local. Les chemins observés sur un appareil vivent dans `tape-store` avec l'état local des blobs.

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

Exemple d'API plus réaliste :

```rust
pub struct Track {
    pub id: TrackId,
    pub title: String,
    pub album_id: Option<AlbumId>,
    pub artist_id: ArtistId,
    pub tags: Vec<TagId>,
    pub source: TrackSource,
}

pub enum TrackSource {
    LocalFile { path: PathBuf },
    CachedBlob { blob_id: BlobId },
    RemoteBlob { blob_id: BlobId, node: NodeId },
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

### `tape-ui`

La UI desktop est maintenant réécrite sur `GPUI`.

État actuel :
- fenêtre native ouverte par `GPUI` ;
- header de contenu avec tags, groupement et recherche ;
- modal de recherche centré ;
- liste des morceaux du catalogue local ;
- lecture au clic avec construction d'une tracklist depuis la vue courante quand elle est vide ;
- top panel de lecture avec `previous`, `play/pause`, `next`, progression scrubable à la souris, shuffle/repeat et ouverture du panneau queue ;
- panneau tracklist branché sur la file applicative réelle ;
- le panneau tracklist affiche seulement une fenêtre limitée ;
- à l'ouverture, cette fenêtre place le morceau courant en haut une seule fois ;
- le panneau tracklist peut être vidé explicitement ;
- panneau tags encore placeholder.
- dette technique actuelle : le code UI reste encore trop concentré dans un seul fichier, avec un input de recherche maison, aucune virtualisation de liste et aucune vraie couche de thème.

### `tape-store`

Le stockage local persiste :
- les métadonnées ;
- le journal d'opérations ;
- l'état de réplication ;
- la présence locale des fichiers ;
- les blobs audio.

Le choix cible est l'écosystème Turso. La frontière du stockage doit donc rester assez étroite pour accueillir l'implémentation réelle sans contaminer le reste de l'architecture.

### `tape-replication`

La réplication n'intervient qu'entre appareils.

Elle synchronise :
- le journal d'opérations ;
- l'état de convergence ;
- les demandes et statuts de transfert.

Elle ne sert pas d'interface locale entre la UI et le catalog node.

Le protocole actuel est volontairement simple. À terme, la couche devra probablement distinguer :
- signal de réveil / notification ;
- synchronisation métier par journal d'opérations ;
- transfert de blobs ;
- politique locale de téléchargement.

### `tape-ui`

L'interface graphique vient maintenant après le CLI, avec une première fenêtre native simple en `GPUI`.

État actuel :
- la crate ouvre une fenêtre native avec `GPUI` ;
- elle liste les morceaux du catalogue local ;
- elle permet de sélectionner un morceau puis de lancer `play/pause` ;
- elle affiche l'état courant du player et la piste en cours ;
- elle expose déjà le header de contenu, les panneaux latéraux placeholders et le modal de recherche.

## Décisions de départ

- Tags uniquement, pas de playlist comme primitive métier.
- Un unique exécutable final par appareil.
- Le catalog node, le player et la UI vivent dans le même process.
- La réplication réseau a lieu entre appareils, pas entre composants locaux.
- Modèle de merge dès le début.
- Les changements synchronisés sont des opérations, pas de simples remplacements d'objets complets.
- Les règles de merge dépendent du type de donnée :
  - tags : ensemble répliqué ;
  - compteurs d'écoute : compteurs par device ;
  - champs éditables : politique explicite de conflit ;
  - état purement local : non synchronisé.
- CLI avant UI.
- Réutiliser des bibliothèques et protocoles existants dès que cela réduit le risque.

## Priorité actuelle

Le socle catalogue + réplication + blobs + player est déjà en place.

La priorité a donc changé :
1. enrichir la base UI `GPUI` : navigation plus solide, import local, tags, vues de sync et downloads ;
2. raffiner `tape-app` pour éviter que la UI pilote trop directement les services ;
   ce point est maintenant partiellement traité avec un snapshot observable et des commandes non bloquantes, mais le découpage interne reste à faire.
3. raffiner ensuite le player : volume, queue enrichie, contrôles système, pipeline audio plus fin ;
4. améliorer la sync : réveil entre pairs, file de téléchargements, tests réseau déterministes.

## TODO

- Raffiner la base `GPUI` actuelle : input texte plus complet, modaux plus riches, virtualisation de listes si nécessaire, et surfaces additionnelles pour import/tags/sync/download.
- Déplacer plus de logique de présentation dans `tape-app` pour éviter que `tape-ui` fasse trop de coordination locale elle-même.
- Enrichir la référence de vue envoyée à `tape-app` quand les vrais filtres tags arriveront, pour que la dérivation de tracklist reste correcte même avec chargement partiel.
- Découper `tape-ui` en sous-modules stables : `window_header`, `player_bar`, `library_view`, `search_modal`, `theme`, `icons`.
- Remplacer le polling de `sync watch` par un vrai mécanisme de réveil entre nœuds. Le bon modèle visé reste probablement `notify/wakeup + pull`, pas du push aveugle d'opérations.
- Remplacer le transport TCP JSON actuel par une couche mieux structurée dès que le protocole cesse d'être expérimental. Le format actuel est acceptable pour valider la réplication, pas comme point final.
- Ajouter une vraie file de transferts de blobs : priorités, reprise après interruption, limite de bande passante, état détaillé par téléchargement.
- Ajouter des tests réseau déterministes avec `turmoil` pour couvrir partitions, reconnexions, doublons et réordonnancement.
- Définir un vrai moteur de scan incrémental avec surveillance locale des dossiers. Le repo d'inspiration suggère `notify` pour ça.
- Découper davantage le player actuel en couches plus nettes : décodage média, pipeline audio, devices de sortie, contrôleurs système, queue et session.
- Évaluer explicitement les crates externes suivantes pour les prochaines phases :
  - décodage audio et backend plus fin : `symphonia`
  - sortie audio bas niveau si `rodio` devient trop limitant : `cpal`
  - resampling : `rubato`
  - surveillance filesystem : `notify`
  - checkpoints binaires légers hors base si nécessaire : `postcard`
