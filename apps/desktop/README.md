# apps/desktop

## But

Adapter la couche applicative vers une interface utilisateur desktop réelle.

La UI desktop actuelle repose maintenant sur `GPUI`, conformément au découpage visé dans le README et la roadmap. Le package contient aussi le petit bootstrap binaire qui instancie `TapeApp`.

Le repo d'inspiration montre qu'une UI de lecteur de musique finit vite avec beaucoup de surface :
- bibliothèque ;
- recherche ;
- queue ;
- paramètres ;
- disponibilité locale ;
- contrôles de lecture ;
- command palette ;
- écrans de debug.

Le rôle de l'adaptateur desktop n'est pas d'inventer le métier, mais d'organiser ces surfaces.

## Possède

- vues ;
- wiring UI ;
- traduction des actions utilisateur en commandes applicatives.
- sélection locale courante ;
- affichage de l'état du player.

## Interfaces publiques

- point d'entrée UI ;
- helpers de boot temporaires.

Interface actuelle concrète :
- `run(app)`

Lancement depuis la racine :
- `cargo run tape`
- `cargo run tape --db ./device.db` (each device database is its own device: two `--db` give two devices on one machine)
- `cargo run tape --offline` (pas de synchronisation avec les autres appareils ; il n'y a pas d'option de port : le réseau demande son port à l'OS)

## Dépendances

- `tape-app`, `tape-core`, `tape-import-export`, `tape-network`, `tape-notifications`, `tape-player`

Découpage interne actuel :
- `src/main.rs` : arguments, assemblage de `TapeApp` avec ses services (stockage, player, import, notifications) ;
- `src/lib.rs` : fenêtre, actions et raccourcis clavier ;
- `src/root.rs` et `src/root/*.rs` : l'état de la vue racine (`TapeRoot`), les subscriptions, les commandes, le clavier, la recherche, les tags ;
- `src/components/*.rs` : une surface par fichier (en-tête de fenêtre, listes, détails, panneaux, modals, téléchargements) ;
- `src/icons.rs`, `src/assets.rs`, `src/theme.rs`.

Inspirations concrètes retenues du repo observé :
- surface de recherche distincte de la bibliothèque ;
- surfaces de debug réelles pour voir l'état du player et de la sync ;
- branchement séparé des contrôles système et des vues de lecture ;
- possibilité d'avoir plus tard une command palette ou des raccourcis globaux sans polluer le métier.

État actuel :
- cette crate ouvre une fenêtre native `GPUI` ;
- `TapeApp::open` rend la main tout de suite : la fenêtre affiche « Opening… » tant que l'état est `Loading` ;
- elle consomme des subscriptions séparées par surface (`player`, `catalog`, `tracklist`, `search_palette`, `tags`, `track_tags`, `status`, `library_info`, `listening_stats`, `downloads`) au lieu d'un snapshot applicatif unique ;

Le nom de bibliothèque ouvre une fenêtre avec les sections Listening (par défaut),
Devices, Downloads et Leave library. Listening affiche les statistiques de toute
la bibliothèque par semaine, mois, année ou depuis le début. La période choisie
reste en mémoire pendant l'exécution ; les données sont relues à l'ouverture et
au changement de période, sans rafraîchissement continu.
- elle affiche les vues pistes, albums, détail album, artistes et détail artiste (commandes `ShowTracks`, `ShowAlbums`, `ShowArtists`, `OpenAlbum`, `OpenArtist`, `ClosePage`) ;
- le panneau de gauche contient la recherche (Ctrl-P / ⌘P), le filtre « On this device », les entrées Tracks / Albums / Artists et la liste des tags ;
- la vue pistes est virtualisée, triable par titre, album, artiste ou durée, avec statut du fichier (local, distant, téléchargement) ; elle charge les pistes par fenêtres de 1024 lignes et ne redemande pas une fenêtre tant que les lignes visibles sont dans celle déjà demandée et qu'aucune vue n'est arrivée (sinon l'app abandonne chaque réponse pour la demande suivante) ;
- un titre de contenu apparaît quand une sélection de tags est active ;
- le modal de recherche, centré, liste artistes, albums et pistes (« Show N more... ») ; un artiste ou un album ouvre sa page, une piste ouvre son album (son artiste sans album), et le clic du milieu sur une piste la met en `Play next` ;
- le header de fenêtre expose le bouton settings, le bouton d'import (si l'appareil sait importer), le nom de la bibliothèque avec un chevron et, pendant un téléchargement, un bouton `Downloads` ; ils sont à gauche, et à droite sous macOS ;
- le modal settings règle les notifications (permission, erreurs de téléchargement, changements de morceau) ;
- le clic sur le nom de bibliothèque ouvre un modal d'information : appareils de la bibliothèque (état de sync, `Remove`), `Add a device` qui génère un code d'invitation, chemin des fichiers avec téléchargement ou suppression de toute la bibliothèque, et `Leave library` (deux clics) ;
- le modal `Downloads` liste les téléchargements en cours, avec `Cancel`, `Cancel all` et `Retry` ; un modal `Not enough space` apparaît quand un téléchargement ne tient pas sur le disque ;
- elle affiche un écran de démarrage dédié quand il n'y a pas de bibliothèque, avec `Create library` et `Join a library`, et un écran « Your library is empty » avec `Import music` quand elle est vide ;
- le code d'invitation tapé reste local à la UI ; sa soumission passe par `SetupCommand::JoinLibrary { code }`, et une erreur revient par le statut de l'écran de démarrage ;
- elle lance la lecture au clic sur une piste locale (`PlaybackCommand::Play(Order::StartingAt(track_id))`) ; les pistes absentes de l'appareil ne se lancent pas ;
- les boutons `Play` et `Shuffle` (en-tête des listings, pages album et artiste) lancent la vue affichée (`Order::Canonic` ou `Order::Random`) et sont inactifs sans piste sur l'appareil ;
- Ctrl/⌘-clic et Shift-clic sélectionnent plusieurs pistes ; le clic droit ouvre un menu (`Play`, `Play next`, `Add to queue`, `Download`, `Remove from this device`, `Tags…`) ;
- elle affiche la piste courante, la position et quelques erreurs utilisateur simples ; la position avance par repaint toutes les 500 ms pendant la lecture, à partir de la position portée par l'état du player ;
- elle permet de scrubber la barre de progression à la souris avec `seek` au relâchement ;
- le panneau tracklist (Ctrl-Alt-B / ⌘-Alt-B) affiche la file applicative réelle (déjà jouées, à venir, file d'attente), se centre sur le morceau courant à l'ouverture et expose une action `Clear` ;
- le panneau tags liste les tags connus avec leurs compteurs ; un clic filtre, `Reset` annule le filtre, le bouton `+` ouvre le modal `New tag` et le clic droit propose `Download tag` / `Remove from this device` ;
- la vue pistes expose un bouton tag par piste, avec un menu scrollable qui place les tags déjà assignés en tête et permet d'ajouter/retirer un tag ;
- le menu tag de piste peut ouvrir le modal `New tag` ;
- les icônes passent par un `AssetSource` GPUI dédié et un module `icons` ;
- la police de l'interface, IBM Plex Sans (Regular, Medium, SemiBold, Bold), est embarquée dans le binaire (`assets/fonts`, chargée par `assets.rs`) et nommée sur l'élément racine, ainsi que sur les infobulles et les aperçus de glisser-déposer que GPUI place hors de lui : le texte ne dépend pas des polices du système (seulement pour les glyphes qu'elle n'a pas, comme le japonais) ;
- les SVG restent éditables directement dans `../../assets/icons/*.svg` et se dessinent en `black` (GPUI les utilise comme masque, voir `../../assets/icons/README.md`) ;
- le modal d'import choisit un dossier, compte les fichiers audio, puis affiche une barre de progression et un message par phase pendant l'import ; `Stop importing` l'interrompt ;
- le modal `Join a library` saisit le code affiché par l'autre appareil ;
- les vues album/artiste et la liste des pistes affichent les pochettes locales, avec fallback visuel ;
- les boutons de téléchargement existent sur les pistes, albums, artistes et tags ; ils appellent les commandes de `tape-app` ;
- l'éditeur de métadonnées s'ouvre par `Edit metadata…` (une piste), `Edit N tracks…` (sélection), Ctrl-I / ⌘I (sélection) ou `Edit album` (page album) : chaque champ (titre, artiste, artiste d'album, album, piste, disque, année, pochette) est Keep / Set / Clear, un champ dont les pistes diffèrent affiche « Mixed » et reste Keep tant qu'on n'y tape rien ; titre et artiste sont requis, les nombres sont des entiers positifs ;
- `Save` écrit seulement ce qui diffère, en une transaction comparée aux valeurs chargées (`TapeApp::edit_tracks`) : si un champ a changé ailleurs, rien n'est écrit, le modal reste ouvert et montre la nouvelle valeur ; Escape avec des changements demande un second Escape ;
- une pochette vient d'un fichier (`Choose image…`) ou, si l'appareil sait importer, d'une recherche MusicBrainz / Cover Art Archive lancée seulement par un clic (`Find online…`, attribution et MBID affichés) ; l'image est préparée par `TapeApp::prepare_cover` au moment du `Save` ;
- `Library care` (barre supérieure) lance un scan local (`TapeApp::scan_library`, jamais le réseau) : infos manquantes et albums partagés entre plusieurs crédits (ouvrent l'éditeur), suggestions (tableau avant / après, `Apply`, `Keep current`, `Skip`), pochettes manquantes (fichier ou recherche en ligne), doublons comparés côte à côte (`Keep both` ou `Skip` : rien n'est supprimé ni fusionné) ; ce qui est traité ou gardé ne revient qu'au scan suivant ;
- `src/components/text_input.rs` est un vrai champ texte (IME, sélection, presse-papiers, Tab), porté de l'exemple `input.rs` de GPUI ; l'éditeur l'utilise ;

TODO proche :
- renommer un tag ;
- travailler la navigation, l'input de recherche et les surfaces avant de discuter polish visuel sérieux.

Dette technique actuelle :
- la recherche, la création de tag, le nom de bibliothèque et le code d'invitation reposent encore sur une édition clavier manuelle (`TextInput` pourrait les remplacer) ;
- la couche de style reste codée en dur dans les vues ;
- `src/root.rs` est encore un gros fichier (état de la vue racine, fenêtre, rendu).

Flux icônes actuel :
- le code UI référence des `Icon` logiques, pas des noms de fichiers dispersés ;
- `assets.rs` branche `GPUI::AssetSource` sur `../../assets/` (partagé avec mobile) ;
- `icons.rs` mappe chaque icône logique vers `icons/*.svg` ;
- le rendu passe par `svg().path(...)` avec `text_color(...)`, donc la couleur vient du style plutôt que du fichier SVG.

## Ne doit pas faire

- accéder directement au stockage ;
- réimplémenter le modèle métier ;
- parler au réseau sans passer par la couche applicative.

Le remplacement d'une tracklist avec des pistes encore à jouer demande confirmation
(Cancel / Erase and play). Les clics dans la tracklist déplacent la tête sans confirmation.
Les flèches du panneau et de Queue parcourent les pages ; le glisser-déposer échange les
pistes entre historique, pistes à venir et ajouts, sauf la piste courante.

The single-track metadata editor shows read-only file size, format, bitrate (kb/s)
and sample rate (Hz). Technical audio properties are probed from the local file
on a blocking worker; unavailable properties are labeled “Unavailable”.
