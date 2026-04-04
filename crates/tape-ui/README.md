# tape-ui

## But

Adapter la couche applicative vers une interface utilisateur, à terme via GPUI.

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

## Interfaces publiques

- point d'entrée UI ;
- helpers de boot temporaires.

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
- cette crate reste un squelette ;
- elle peut maintenant s'appuyer sur un catalogue, une réplication et un player réellement utilisables.

## Ne doit pas faire

- accéder directement au stockage ;
- réimplémenter le modèle métier ;
- parler au réseau sans passer par la couche applicative.
