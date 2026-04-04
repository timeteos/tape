# tape-app

## But

Couche d'orchestration interne du binaire final.

Elle relie UI, player, catalog node, réplication et stockage dans un seul process.

Le repo d'inspiration suggère aussi qu'il faudra probablement y faire converger :
- settings ;
- services d'intégration système ;
- bus d'événements internes ;
- tâches de fond locales.

## Possède

- composition des composants ;
- flux de commandes de haut niveau ;
- diffusion des événements applicatifs.
- coordination des tâches de fond locales : sync watch, téléchargements, import incrémental, contrôleurs système.

État actuel :
- la crate est encore très légère ;
- elle n'orchestre pas encore réellement le catalogue, le player et la réplication ;
- c'est la prochaine grosse zone de travail avant `tape-ui`.

## Interfaces publiques

- shell applicatif ;
- futurs services utilisés par la UI.

Découpage interne visé :
- `commands`
- `queries`
- `events`
- `settings`
- `services`
- `background_tasks`

Le repo d'inspiration suggère que cette crate portera probablement aussi :
- les bridges entre modèles UI et services internes ;
- les adaptateurs d'intégration OS qui ne doivent pas vivre dans `tape-ui` ;
- le wiring des watchers locaux et du moteur de réplication.

## Ne doit pas faire

- définir le protocole réseau ;
- contenir le backend de stockage ;
- contenir le rendu UI concret.
