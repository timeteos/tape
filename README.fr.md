# Tape

[English](README.md) · **Français** · [tapeplayer.app](https://tapeplayer.app/fr/)

**Ta musique, synchro.** *(En développement)*

Tape est un lecteur de musique pour les gens qui possèdent leur musique. Il synchronise ta bibliothèque sur tous tes appareils. Tape se veut rapide, simple et élégant (on n’y est pas encore tout à fait).

<p>
  <a href="website/screenshots/home.png"><img src="website/screenshots/home.png" alt="L’accueil de Tape sur ordinateur, avec les albums écoutés récemment et Animals de Pink Floyd ouvert" width="580"></a>
  <a href="website/screenshots/mobile_player.PNG"><img src="website/screenshots/mobile_player.PNG" alt="Tape qui joue Atoms for Peace de Four Tet sur un téléphone" width="172"></a>
</p>

## Installer

Tu préfères le compiler toi-même ? Voir [Compiler Tape](#compiler-tape).

- **Linux (x86-64, Wayland)** :
  ```sh
  curl -fsSL https://tapeplayer.app/install.sh | sh
  ```
  Lance cette commande dans un terminal, sur un ordinateur x86-64 sous Wayland ([lire le script](website/install.sh)).
- **macOS** :
  - **Apple silicon** : [Télécharger le .dmg](https://gitlab.com/timete_OS/tape/-/releases/permalink/latest/downloads/tape-macos-arm64.dmg)
  - **Intel** : Tu devrais installer Linux sur ta machine. Ensuite, Tape est à une commande près.
- **Windows (x86-64)** :
  [Télécharger le .exe](https://gitlab.com/timete_OS/tape/-/releases/permalink/latest/downloads/tape-windows-x86_64.exe) — Mets-le dans un dossier où tu peux écrire pour avoir les mises à jour automatiques. Aucune idée de comment marche ce système, débrouille-toi.
- **iOS** :
  [Rejoindre la bêta TestFlight](https://testflight.apple.com/join/x7BkBg4X), puis associe-le à Tape sur ton ordinateur.
- **Android** :
  1. [Rejoindre le groupe des testeurs](https://groups.google.com/g/get-taped) — clique sur « Rejoindre le groupe » avec le compte Google de ton téléphone.
  2. [Devenir testeur](https://play.google.com/apps/testing/com.timo_obrecht.tape) — même compte. Si la page dit que l’appli n’est pas disponible, attends quelques minutes et recharge.
  3. [Installer Tape depuis Google Play](https://play.google.com/store/apps/details?id=com.timo_obrecht.tape) — sur ton téléphone, puis associe-le à Tape sur ton ordinateur.

## L’histoire

*Je voulais juste ma musique sur mon téléphone.*

J’ai commencé à écouter de la musique sur un vieil iPod de mon père. Un iPod shuffle de première génération avec 512 Mo de stockage, de quoi mettre environ 300 chansons à l’époque. Pour choisir ce qu’il y avait dessus, je devais le synchroniser depuis l’iMac familial. J’avais ma propre playlist, que je mettais à jour au fil de mes découvertes dans la bibliothèque musicale de l’ordinateur.

Les années passent. J’use quelques appareils avant d’avoir mon premier téléphone. Un Samsung Galaxy Trend Lite, un horrible processeur monocœur, 512 Mo de RAM. La misère. Pour garder ma musique synchronisée, je passe à Google Play Musique. C’est génial. On peut y envoyer ses propres fichiers audio et Google les héberge gratuitement, donc on les retrouve sur tous ses appareils.

Les années passent. Google Play Musique meurt. J’ai un iPhone et je suis revenu à iTunes pour synchroniser ma musique. J’utilise Linux sur mon ordinateur, donc une fois de plus je dois attendre d’être devant l’iMac familial pour ajouter des chansons sur mon téléphone. Et iTunes est une vraie poubelle pour la synchronisation. Tout marche à peine et a l’air bâclé. On sent bien que le service de streaming payant passe en premier.

Les années passent et j’en ai marre. Marre de supporter l’interface moche, illisible et incohérente d’Apple, marre des bugs d’iTunes et marre de devoir utiliser macOS pendant que la plateforme se transforme en cirque permanent conçu pour des gens qui n’aiment pas se servir d’un ordinateur.

Les années passent, la science et le capital-risque nous offrent des demi-dieux infatigables qui codent mieux que je ne le ferai jamais. Maintenant, je peux construire le logiciel qui me manquait en leur murmurant à l’oreille pour quelques centimes, et ça me remplit de joie, d’émerveillement et d’une légère envie de flinguer des luddites.

J’utilise Tape depuis le 10 décembre 2026. J’ai passé beaucoup de temps sur mon ordinateur à éditer ma bibliothèque, je l’écoute sur mon téléphone, et je crois que ça me plaît.

## Ce que ça fait

### Synchronise ta bibliothèque

Associe ton téléphone avec un code : tes appareils se parlent directement sur ton réseau local, sans serveur entre les deux. Mets un tag sur un album depuis ton ordinateur et il apparaît sur ton téléphone, avec la même pochette, la même description et le même ordre des morceaux, et le téléphone garde les tags de ton choix téléchargés pour l’écoute hors ligne.

<p>
  <a href="website/screenshots/tag-and-tracklist.png"><img src="website/screenshots/tag-and-tracklist.png" alt="Le tag lendemain sur ordinateur avec sa pochette, sa description et ses morceaux, à côté de la liste de lecture qui joue Rewind de Sylvan Esso" width="580"></a>
  <a href="website/screenshots/mobile_library.PNG"><img src="website/screenshots/mobile_library.PNG" alt="La bibliothèque sur mobile, avec la même pochette lendemain à côté du tag amis" width="172"></a>
</p>

### Donne de la musique

Tu possèdes ta musique : tu peux donc la donner. Que ce soit le nouvel album d’un groupe de niche ou ta super compilation, partage-la avec tes amis en direct. Pratique pour donner une playlist à ton crush. Il suffit d’être dans la même pièce 👉👈

<p>
  <a href="website/screenshots/give-code.png"><img src="website/screenshots/give-code.png" alt="Un téléphone qui donne le tag amis : sa pochette de montagne, 63 morceaux, un QR code et le même code en lettres" width="240"></a>
  <a href="website/screenshots/give-offer.png"><img src="website/screenshots/give-offer.png" alt="Un autre téléphone à qui on le propose : « iPhone gives you amis », avec la même pochette et les boutons Accept et Decline" width="240"></a>
</p>

### Contrôle n’importe quel lecteur

Contrôle n’importe quel appareil depuis n’importe quel appareil. Ça marche bien (tant que ton réseau n’est pas pourri).

<p>
  <a href="website/screenshots/remote-player.PNG"><img src="website/screenshots/remote-player.PNG" alt="Le choix du lecteur sur un téléphone, avec ce téléphone, un iPhone 17, BatLaptop qui joue Radioactivity de Kraftwerk et un Mac, et un réglage du volume sous chaque ordinateur" width="240"></a>
</p>

### Tu le trouveras quand même

Une bonne recherche plein texte (pour de vrai, j’ai passé du temps à l’évaluer).

<p>
  <a href="website/screenshots/fulltext-search.PNG"><img src="website/screenshots/fulltext-search.PNG" alt="Une recherche « rhe neatles » sur mobile, qui trouve Tomorrow Never Knows, les Beatles, Revolver et Abbey Road" width="240"></a>
</p>

### Classe tes morceaux, deux par deux

Tu vas vivre ce que ça fait de devoir choisir lequel de tes enfants sacrifier pour enfin obtenir un classement mathématiquement correct de tes chansons.

<p>
  <a href="website/screenshots/elo-ranking.PNG"><img src="website/screenshots/elo-ranking.PNG" alt="Un duel entre Close To Me de The Cure et Calling All The Gods de Feist, au-dessus du classement mené par Home de LCD Soundsystem" width="240"></a>
</p>

### Statistiques d’écoute

Tu vas enfin pouvoir répondre à « Et toi, t’écoutes quoi comme musique ? » *(Pas encore de capture d’écran — moche pour l’instant.)*

### Édition des métadonnées aux petits oignons

Modifie les titres, les albums, les pochettes, et plusieurs artistes par morceau avec leur nom de tri. Library care passe toute ta bibliothèque en revue pour trouver ce qui cloche : noms d’artiste qui en contiennent deux, noms de tri manquants, infos et pochettes manquantes, albums éclatés, doublons. Un clic corrige, et la modification se synchronise sur tes autres appareils.

<p>
  <a href="website/screenshots/library-care.png"><img src="website/screenshots/library-care.png" alt="Library care sur ordinateur : 353 points à vérifier sur 7057 morceaux, avec la suggestion de séparer « The Velvet Underground &amp; Nico » en deux artistes et de définir des noms de tri" width="380"></a>
  <a href="website/screenshots/metadata-edition.png"><img src="website/screenshots/metadata-edition.png" alt="La fenêtre d’édition de Laugh Track de The National et Phoebe Bridgers sur ordinateur, avec sa pochette, ses deux artistes et leurs noms de tri" width="380"></a>
</p>

## Feuille de route

*Où on en est.*

### Fait

- [x] Lecture de musique
- [x] Synchronisation entre appareils
- [x] Téléchargements en arrière-plan sur mobile
- [x] Statistiques d’écoute
- [x] Barre de défilement stylée
- [x] Bon outil d’édition de la bibliothèque
- [x] AirPlay 1
- [x] Défilement fluide sur le Galaxy A3 de 2014 (Snapdragon 410 quadricœur, 1,2 GHz, 1,5 Go de RAM)
- [x] De meilleurs gestes sur mobile (toujours pas terribles)
- [x] Images d’artistes
- [x] Normalisation du volume (par album, ce qui n’est pas idéal)
- [x] Paroles (le strict minimum)
- [x] Glisser-déposer des fichiers, pour l’import comme pour l’export
- [x] Des infos de démarrage correctes
- [x] Des indicateurs de synchro fiables (association, synchro en cours, dernière synchro, échec)
- [x] Installation et mises à jour
- [x] Rapports de bug et télémétrie de base : des comptes et des infos système, jamais de noms, de titres ni de chemins. Un interrupteur dans les réglages la coupe, et les réglages montrent exactement ce qui est envoyé.
- [x] Contrôle à distance
- [x] Donner des morceaux à une autre bibliothèque (c’était dans « ça n’arrivera sûrement jamais »)

### Avant la sortie

- [ ] Un changement de morceau rapide sur l’A3
- [ ] Des tests pilotés par des agents
- [ ] Un vrai nom de tri pour les groupes en « The » (`Cure, The`) au lieu d’un bricolage

### Après la sortie

- [ ] Ranger le bazar dans les réglages
- [ ] Garder la position de lecture (les systèmes mobiles tuent vite l’appli)
- [ ] Refaire l’écran d’accueil
- [ ] Personnalisation du thème
- [ ] Mini-lecteur
- [ ] Changer de bibliothèque
- [ ] AirPlay sur Android
- [ ] Une version sans interface pour les NAS
- [ ] Import automatique des paroles (ou génération par un minuscule réseau de neurones ?)
- [ ] Plein de langues

### Jamais

- Les cartes SD sur Android
- Une interface « Liquid Glass »

### J’aimerais bien, mais ça n’arrivera sûrement jamais

- Intégration Bandcamp
- Google Cast ? Ça existe encore ?
- Réécriture en Bend
- Virer GPUI et compiler directement vers Xe, gfx et agx

## Compiler Tape

La version de Rust est fixée dans [rust-toolchain.toml](rust-toolchain.toml). Installe `rustup` et il téléchargera automatiquement la bonne version au premier appel à Cargo. Les builds release passent `--no-default-features` pour omettre la superposition de debug de GPUI.

### Linux

Nécessite une session Wayland. Sous Ubuntu / Debian, installe d’abord les dépendances natives :

```sh
sudo apt-get install build-essential pkg-config cmake libclang-dev libasound2-dev \
  libxkbcommon-dev libfontconfig-dev libwayland-dev libssl-dev libzstd-dev
```

Compiler et lancer Tape :

```sh
cargo run --release --locked -p tape --no-default-features
```

Pour ajouter Tape au menu des applications, lance `./apps/desktop/scripts/install-linux.sh`. Pour produire une archive autonome dans `dist/`, lance `./ci/linux.sh`.

### macOS

Nécessite les Xcode Command Line Tools (`xcode-select --install`) et `rustup`.

Compiler et lancer directement :

```sh
cargo run --release --locked -p tape --no-default-features
```

Ou créer un paquet `Tape.app` signé ad hoc (nécessaire pour les notifications macOS) et un `.dmg` dans `dist/` :

```sh
bash apps/desktop/scripts/bundle-macos.sh --dmg
```

Omets `--dmg` pour un paquet `Tape.app` de debug dans `target/desktop/`.

### Windows

Nécessite Visual Studio Build Tools, le SDK Windows (qui fournit `fxc.exe`) et la chaîne Rust `x86_64-pc-windows-msvc`.

Dans PowerShell (définis `$env:GPUI_FXC_PATH` si `fxc.exe` n’est pas dans le `PATH`) :

```powershell
cargo build --release --locked -p tape --bin tape --no-default-features
```

L’exécutable release (`target\release\tape.exe`) embarque ses icônes et ses polices. Tu peux aussi lancer `./ci/windows.ps1` pour localiser `fxc.exe` automatiquement et produire `dist\tape-windows-x86_64.exe` ainsi qu’un paquet MSIX non signé dans `dist\store\`.

### Vérifications et tests

```sh
cargo check --workspace --all-targets --locked
cargo test --workspace --locked
```

Pour rejouer les enregistrements de tests E2E desktop hors ligne sous Linux (nécessite Docker, `uv` et FFmpeg ; aucune clé API requise) :

```sh
cargo build --locked -p tape --bin tape --no-default-features
docker build -t tape-ui-e2e e2e
cd e2e
uv run --locked e2e-test
```

Passe le chemin d’un enregistrement pour ne rejouer qu’un seul test (par exemple `uv run --locked e2e-test recordings/<nom>.zip`), ou lance `BIN=target/debug/tape ./ci/e2e.sh` depuis la racine du dépôt pour exécuter le script E2E complet de la CI.

Voir aussi les instructions pour [les applications mobiles](apps/mobile/README.md), [les tests de l’interface](e2e/README.md), [la CI et les releases](ci/README.md) et [les décisions d’architecture](docs/decisions/README.md).
