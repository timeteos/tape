# tape-ui

## But

Adapter la couche applicative vers une interface utilisateur, à terme via GPUI.

## Possède

- vues ;
- wiring UI ;
- traduction des actions utilisateur en commandes applicatives.

## Interfaces publiques

- point d'entrée UI ;
- helpers de boot temporaires.

## Dépendances

- `tape-app`

## Ne doit pas faire

- accéder directement au stockage ;
- réimplémenter le modèle métier ;
- parler au réseau sans passer par la couche applicative.
