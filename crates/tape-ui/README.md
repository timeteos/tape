# tape-ui

## But

Adapter la couche applicative vers une interface utilisateur réelle.

La UI desktop actuelle repose maintenant sur `GPUI`, conformément au découpage visé dans le README et la roadmap.

Le repo d'inspiration montre qu'une UI de lecteur de musique finit vite avec beaucoup de surface :
- bibliothèque ;
- recherche ;
- queue ;
- paramètres ;
- disponibilité locale ;
- contrôles de lecture ;
- command palette ;
- écrans de debug.

Le rôle de `tape-ui` n'est pas d'inventer le métier, mais d'organiser ces surfaces.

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
- `run(app_shell)`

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
- elle liste les morceaux présents dans le catalogue local ;
- elle consomme maintenant des subscriptions séparées par surface (`player`, `library`, `library_info`, `tracklist`, `search`, `status`, `replication`) au lieu d'un snapshot applicatif unique ;
- le header de fenêtre expose maintenant un bouton settings à gauche, et le nom/statut de bibliothèque à droite ;
- le clic sur le nom de bibliothèque ouvre un modal d'information avec rôle main-node, taille locale, chemins DB/fichiers et génération de code pour ajouter un device ;
- elle affiche un écran de démarrage dédié quand la bibliothèque est vide, avec les entrées `import music` et `connect to an existing library` ;
- le modal `connect to an existing library` lit maintenant les états de scan, pairing, sync et échec depuis `ReplicationViewModel` ;
- la clé de pairing tapée reste locale à la UI, mais sa validation et sa soumission passent par `AppShell::submit_pairing_code` ;
- elle lance la lecture au clic avec une logique de tracklist dérivée de la vue courante ;
- si une tracklist existe déjà, le clic change le morceau courant sans la réécrire ;
- le panneau tracklist ne reçoit qu'une fenêtre limitée de cette file ;
- à l'ouverture du panneau, cette fenêtre est recentrée une seule fois sur le morceau courant ;
- une fois le panneau ouvert, cette fenêtre ne saute plus automatiquement quand le morceau change ;
- elle affiche la piste courante, la position et quelques erreurs utilisateur simples ;
- elle permet maintenant de scrubber la barre de progression à la souris avec `seek` au relâchement ;
- le panneau tracklist affiche maintenant la file applicative réelle ;
- le panneau tracklist expose aussi une action pour la vider ;
- le panneau tags reste encore un placeholder ;
- les icônes passent maintenant par un `AssetSource` GPUI dédié et un module `icons` ;
- les SVG restent éditables directement dans `assets/icons/*.svg` et utilisent `currentColor` ;
- le modal d'import affiche maintenant une barre de progression (statique) et un message pendant l'import ; le modal se ferme automatiquement et la vue bibliothèque se rafraîchit quand l'import est terminé ;
- le modal "connect to an existing library" passe maintenant par un téléchargement du fichier .db du pair distant au lieu d'un échange d'opérations ;

TODO proche :
- ajouter import, tags, sync status et downloads ;
- ajouter une surface UI pour `allow new device` afin d'afficher la clé de pairing générée par `tape-app` ;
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
- la couche de style reste codée en dur dans les vues ;
- les assets SVG demandent encore un redémarrage de l'app pour être repris proprement.

Découpage à viser rapidement :
- `window_header`
- `player_bar`
- `library_view`
- `search_modal`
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
