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
- `cargo run tape --db ./config.db` (each config database is its own device: two `--db` give two devices on one machine)

## Dépendances

- `tape-app`

Découpage interne visé :
- `library`
- `search`
- `player_controls`
- `downloads`
- `sync_status`
- `settings`
- `debug_tools`

Inspirations concrètes retenues du repo observé :
- surface de recherche distincte de la bibliothèque ;
- surfaces de debug réelles pour voir l'état du player et de la sync ;
- branchement séparé des contrôles système et des vues de lecture ;
- possibilité d'avoir plus tard une command palette ou des raccourcis globaux sans polluer le métier.

État actuel :
- cette crate ouvre maintenant une fenêtre native `GPUI` ;
- elle affiche un header de contenu avec tags, groupement et recherche ;
- elle ouvre un modal de recherche centré ;
- elle affiche les vues pistes, albums, détail album, artistes et détail artiste ;
- elle liste les morceaux présents dans le catalogue local, avec statut et bouton de téléchargement quand un main node est disponible ;
- elle consomme maintenant des subscriptions séparées par surface (`player`, `library`, `library_info`, `tracklist`, `search`, `tags`, `status`, `replication`) au lieu d'un snapshot applicatif unique ;
- le header de fenêtre expose maintenant un bouton settings à gauche, et le nom/statut de bibliothèque à droite ;
- le clic sur le nom de bibliothèque ouvre un modal d'information avec rôle main-node, taille locale, chemins DB/fichiers et génération de code pour ajouter un device ;
- elle affiche un écran de démarrage dédié quand la bibliothèque est vide, avec les entrées `import music` et `connect to an existing library` ;
- le modal `connect to an existing library` lit maintenant les états de scan, pairing, sync et échec depuis `ReplicationViewModel` ;
- la clé de pairing tapée reste locale à la UI, mais sa validation et sa soumission passent par `TapeApp::dispatch(AppCommand::SubmitPairingCode(...))` ;
- elle lance la lecture au clic avec une logique de tracklist dérivée de la vue courante ;
- si une tracklist existe déjà, le clic change le morceau courant sans la réécrire ;
- le panneau tracklist ne reçoit qu'une fenêtre limitée de cette file ;
- à l'ouverture du panneau, cette fenêtre est recentrée une seule fois sur le morceau courant ;
- une fois le panneau ouvert, cette fenêtre ne saute plus automatiquement quand le morceau change ;
- elle affiche la piste courante, la position et quelques erreurs utilisateur simples ;
- elle permet maintenant de scrubber la barre de progression à la souris avec `seek` au relâchement ;
- le panneau tracklist affiche maintenant la file applicative réelle ;
- le panneau tracklist expose aussi une action pour la vider ;
- le panneau tags liste les tags connus avec leurs compteurs et expose une action `New tag` ;
- la vue pistes expose un bouton tag par piste, avec un menu scrollable qui place les tags déjà assignés en tête et permet d'ajouter/retirer un tag ;
- le menu tag de piste et le panneau tags peuvent ouvrir le modal `New tag` ;
- les icônes passent maintenant par un `AssetSource` GPUI dédié et un module `icons` ;
- les SVG restent éditables directement dans `assets/icons/*.svg` et utilisent `currentColor` ;
- le modal d'import affiche maintenant une barre de progression (statique) et un message pendant l'import ; le modal se ferme automatiquement et la vue bibliothèque se rafraîchit quand l'import est terminé ;
- le modal "connect to an existing library" passe maintenant par un téléchargement du fichier .db du pair distant au lieu d'un échange d'opérations ;
- les vues album/artiste affichent les pochettes locales ou téléchargées depuis le main node, avec fallback visuel ;
- les boutons de téléchargement existent sur les pistes, albums et sections artiste ; ils appellent les commandes peer-free de `tape-app` ;

TODO proche :
- ajouter les filtres tags, le renommage et les interactions de téléchargement par tag ;
- enrichir le modal settings, actuellement volontairement vide ;
- affiner le retour visuel du transfert de base lors du pairing (barre de progression réelle basée sur les bytes transférés) ;
- travailler la navigation, l'input de recherche et les surfaces avant de discuter polish visuel sérieux.

Dette technique actuelle :
- la crate est encore très concentrée dans `src/lib.rs` ;
- le root view mélange encore chrome de fenêtre, player bar, liste de bibliothèque et modals locales ;
- le wiring des subscriptions par surface vit encore au root view au lieu d'être encapsulé dans une couche dédiée ;
- la recherche repose encore sur un input texte manuel ;
- la liste de morceaux n'est pas virtualisée ;
- le scrub player reste encore codé en dur dans le root view au lieu d'un composant dédié ;
- la logique de clic sur morceau dépend encore d'un état de bibliothèque simplifié qu'il faudra enrichir quand les vrais filtres tags arriveront ;
- les inputs texte de recherche et création de tag reposent encore sur une édition clavier manuelle.
- la couche de style reste codée en dur dans les vues ;
- les assets SVG demandent encore un redémarrage de l'app pour être repris proprement.

Découpage à viser rapidement :
- `window_header`
- `player_bar`
- `library_view`
- `search_modal`
- `tags_panel`
- `download_prompt`
- `theme`
- `icons`

Flux icônes actuel :
- le code UI référence des `Icon` logiques, pas des noms de fichiers dispersés ;
- `assets.rs` branche `GPUI::AssetSource` sur `assets/` ;
- `icons.rs` mappe chaque icône logique vers `icons/*.svg` ;
- le rendu passe par `svg().path(...)` avec `text_color(...)`, donc la couleur vient du style plutôt que du fichier SVG.

## Ne doit pas faire

- accéder directement au stockage ;
- réimplémenter le modèle métier ;
- parler au réseau sans passer par la couche applicative.
