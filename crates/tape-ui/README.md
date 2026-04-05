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
- elle lance la lecture au clic et permet `play/pause` ;
- elle affiche la piste courante, la position et quelques erreurs utilisateur simples ;
- les panneaux tags et tracklist sont présents mais encore placeholders.

TODO proche :
- sortir la logique de coordination vers `tape-app` ;
- ajouter import, tags, sync status et downloads ;
- travailler la navigation, l'input de recherche et les surfaces avant de discuter polish visuel sérieux.

## Ne doit pas faire

- accéder directement au stockage ;
- réimplémenter le modèle métier ;
- parler au réseau sans passer par la couche applicative.
