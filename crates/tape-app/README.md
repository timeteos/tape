# tape-app

## But

Couche d'orchestration interne du binaire final.

Elle relie UI, player, catalog node, réplication et stockage dans un seul process.

## Possède

- composition des composants ;
- flux de commandes de haut niveau ;
- diffusion des événements applicatifs.

## Interfaces publiques

- shell applicatif ;
- futurs services utilisés par la UI.

## Ne doit pas faire

- définir le protocole réseau ;
- contenir le backend de stockage ;
- contenir le rendu UI concret.

