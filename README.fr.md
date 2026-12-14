# Tape

[English](README.md) · **Français**

Tape est un lecteur de musique personnel multiplateforme, centré sur une bibliothèque locale que je possède réellement et que je peux synchroniser entre mes appareils.

Le problème à résoudre n’est pas celui du streaming grand public. Mon objectif est plus simple et plus précis. Je veux pouvoir

- importer mes fichiers audio une seule fois
- retrouver ma bibliothèque sur plusieurs appareils
- choisir quels morceaux télécharger sur chaque appareil
- garder une interface rapide, simple et propre

## Essayer

- **Linux (x86_64, Wayland)** :
  ```sh
  curl -fsSL https://gitlab.com/timete_OS/tape/-/raw/main/website/install.sh | sh
  ```
- **iOS** : [Bêta TestFlight](https://testflight.apple.com/join/x7BkBg4X)

## Histoire

J’ai commencé à écouter de la musique sur un vieil iPod de mon père. Un iPod shuffle de première génération, 512 Mo de capacité, soit environ 300 morceaux de l’époque. Pour choisir mes morceaux, je devais les synchroniser depuis l’iMac familial. J’avais ma propre playlist, que je mettais à jour au fur et à mesure de mes explorations de la bibliothèque centrale de l’ordinateur.

Avec les années, mes appareils ont changé, jusqu’à mon premier téléphone. Un Samsung Galaxy Trend Lite, un CPU monocœur horrible, 512 Mo de RAM, une purge. Pour continuer à synchroniser ma musique, je suis passé à Google Play Music. Le service était génial. On pouvait y envoyer nos propres fichiers audio et Google nous offrait l’hébergement, ce qui nous permettait de les retrouver sur tous nos appareils.

Les années passent. Google Play Music décède. J’ai un iPhone et j’utilise à nouveau iTunes pour synchroniser ma musique. J’utilise Linux sur mon ordinateur, je dois donc encore attendre de retrouver l’iMac familial pour ajouter des morceaux sur mon téléphone. De plus, iTunes est une daube sans nom pour la synchronisation. Tout marche mal et semble mal fichu. On sent bien que la priorité est donnée au service de streaming payant.

Les années passent et j’en ai vraiment marre. Marre de devoir subir l’UI moche, illisible et incohérente d’Apple, marre des bugs d’iTunes et marre de devoir utiliser macOS alors que la plateforme devient un cirque permanent conçu pour des gens qui n’aiment pas utiliser un ordinateur.

Les années passent et la science, le capital-risque et les nerds de Twitter nous donnent des demi-dieux capables de coder inlassablement mieux que je ne le ferai jamais. Pour 42 € par mois (Codex + Claude + Antigravity), je peux construire les logiciels qui me manquent. Que cette technologie soit réelle me remplit de joie et d’émerveillement et me donne envie de fusiller des luddites.

## Produit

Tape repose sur quelques principes simples.

- La bibliothèque appartient à l’utilisateur.
- Les métadonnées se synchronisent entre les appareils.
- Chacun choisit les fichiers audio à télécharger sur chaque appareil.
- L’organisation de la musique repose uniquement sur des tags.

Il n’y a pas de notion de playlist comme objet métier distinct. Les playlists sont un sous-ensemble des tags.

### Exemples de tags

- `espada`
- `❤️ ;)`
- `^= positively happy`
- `download-phone`
- `♧ promenade au parc`
- `🥦brocolis`

**Le problème des tags.** Si chaque tag définit un ordre pour ses morceaux, quel ordre retenir pour l’union ou l’intersection de plusieurs tags ?

## Architecture

Chaque appareil exécute un seul binaire qui embarque l’interface, le lecteur audio et le `catalog node`.

Le `catalog node` maintient le catalogue musical local, applique les opérations métier, matérialise l’état courant et le réplique sur le réseau dès qu’une connexion est disponible.

Le projet est organisé en espace de travail Rust. Les [décisions d’architecture](docs/decisions/README.md) détaillent notamment [le journal d’opérations, sa projection SQL et le protocole de réplication](docs/decisions/0001-operation-log-and-replication.md) ainsi que [le découpage en crates](docs/decisions/0002-crate-layout.md).

### Vue d'ensemble

La version de Rust est fixée dans `rust-toolchain.toml`. Rustup l’installe au premier appel à Cargo. Sous Ubuntu, installez les dépendances natives, puis vérifiez le projet et lancez les tests.

```sh
sudo apt-get install build-essential pkg-config libclang-dev libasound2-dev \
  libxkbcommon-dev libfontconfig-dev libwayland-dev libssl-dev libzstd-dev
cargo check --workspace --all-targets --locked
cargo test --workspace --locked
```

Sous Linux, Tape nécessite une session Wayland. GPUI et son moteur d’affichage utilisent la même révision de Zed.

Voir aussi les instructions pour [les applications mobiles](apps/mobile/README.md), [les tests de l’interface](e2e/README.md) et [les builds GitLab](ci/README.md).

## Feuille de route

- [x] Lecture de musique
- [x] Synchronisation entre appareils
- [x] Téléchargement en arrière-plan sur mobile
- [x] Statistiques d’écoute
- [x] Barre de défilement sympa
- [x] Bon outil d’édition de la bibliothèque
- [x] AirPlay 1
- [x] Défilement rapide sur le Galaxy A3 de 2014 (Snapdragon 410 à quatre cœurs, 1,2 GHz, 1,5 Go de RAM)
- [x] Meilleurs gestes sur mobile (toujours pas géniaux)
- [ ] Accélérer le passage d’un morceau à l’autre sur l’A3
- [x] Corriger les informations du parcours de découverte
- [ ] Tests pilotés par des agents
- [x] Photos des artistes
- [x] Normalisation du volume (par album, ce qui n’est pas idéal)
- [x] Affichage des paroles
- [x] Indicateurs de synchronisation fiables (appairage, synchronisation en cours, dernière synchronisation, échec)
- [x] Glisser-déposer des fichiers à l’import et à l’export
- [ ] Distribution (installation et mises à jour)
- [ ] Télémétrie et signalement des bugs
- [ ] Remplacer l’astuce qui ignore automatiquement « The » lors du tri par une règle de Library care qui suggère un vrai nom de tri (par exemple `Cure, The` pour The Cure), exporté comme les autres métadonnées

### Après la sortie

- [ ] Télécommande
- [ ] Enregistrer la position de lecture dans la base locale (utile sur mobile, où le système a parfois la gâchette facile et tue l’appli après une courte pause)
- [ ] Mettre de l’ordre dans les paramètres
- [ ] Revoir l’écran d’accueil
- [ ] Personnalisation du thème
- [ ] Mini-lecteur
- [ ] Remplacer la sérialisation JSON entre Rust et JS par un pont JSI
- [ ] Changer de bibliothèque
- [ ] AirPlay sur Android (assez compliqué puisqu’il faut que ça tourne en arrière-plan)
- [ ] Version sans interface pour NAS (si GPUI compile pour le Web, ça devrait être facile)
- [ ] Import automatique des paroles (ou génération par un tout petit réseau de neurones ?)
- [ ] Renommer la bibliothèque
- [ ] Reprendre automatiquement les téléchargements au retour d’un appareil en récupérant sa nouvelle adresse et de nouveaux tickets après un redémarrage
- [ ] Plein de langues

## Ce que je ne ferai jamais

- [ ] Prise en charge des cartes SD sur Android
- [ ] Interface « Liquid Glass »

## Ce que j’aimerais faire mais ne ferai probablement jamais

- [ ] Intégration de Bandcamp
- [ ] Google Cast ? Ça existe encore ?
- [ ] Réécriture en Bend
- [ ] Supprimer GPUI et compiler directement pour Xe, gfx et agx
- [ ] Envoyer des morceaux à une autre bibliothèque (« Je t’ai fait une playlist, laisse-moi passer chez toi pour me connecter à ton Wi-Fi et te l’envoyer 👉👈 »)
