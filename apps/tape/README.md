# tape

## But

Binaire final exécuté sur un appareil.

Il assemble dans un seul process :
- la UI ;
- le player ;
- le catalog node ;
- la réplication ;
- le stockage local.

Le repo d'inspiration confirme qu'un binaire final propre doit faire peu de choses lui-même :
- initialiser le runtime ;
- initialiser les providers et services ;
- construire l'app ;
- lancer la UI.

## Interfaces

- entrée utilisateur finale ;
- point de boot du produit ;
- aucune API réseau locale.

Responsabilités concrètes visées :
- initialiser le runtime async ;
- ouvrir le store local ;
- construire `tape-app` ;
- brancher `tape-ui` ;
- démarrer les tâches locales nécessaires sans exposer de protocole local entre composants.

État actuel :
- cette crate reste encore un point de boot minimal ;
- l'assemblage réel des services locaux reste à faire dans la prochaine phase.

## Dépendances

- `tape-app`
- `tape-ui`
