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
- la crate ouvre maintenant le store local `libsql` ;
- elle construit le `catalog` et le `player` réels ;
- elle expose une petite API synchrone pour la UI :
  - lister ou rechercher les morceaux ;
  - lire le snapshot du player ;
  - lancer la lecture d'un morceau ;
  - faire `play/pause` selon l'état courant.
- elle reste encore trop mince pour être la vraie couche applicative finale.

## Interfaces publiques

- shell applicatif ;
- futurs services utilisés par la UI.

Interface actuelle concrète :
- `AppShellConfig`
- `AppShell::open`
- `AppShell::list_tracks`
- `AppShell::search_tracks`
- `AppShell::playback_snapshot`
- `AppShell::play_track`
- `AppShell::toggle_playback`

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

TODO proche :
- introduire de vrais modèles de vue au lieu d'exposer directement trop de types du catalogue ;
- déplacer depuis `tape-ui` la logique de sélection, rafraîchissement et mapping d'erreurs ;
- préparer les futures tâches locales de fond sans coupler la UI à `tokio`.
