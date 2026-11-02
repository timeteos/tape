# tape-playback

## But

Sous-système de lecture audio locale.

Le repo d'inspiration montre qu'un player robuste ne doit pas mélanger :
- le décodage ;
- le pipeline audio ;
- la queue ;
- les devices de sortie ;
- les contrôleurs système ;
- les événements exposés à l'app.

## Possède

- une session de lecture locale pilotable en mémoire ;
- une queue légère basée sur des `TrackId` ;
- des événements de lecture et un snapshot observable ;
- l'intégration avec le catalogue pour résoudre les sources locales et enregistrer les métriques d'écoute.

Découpage interne visé :
- `session` : état courant et transitions ;
- `queue` : ordre de lecture, shuffle, repeat ;
- `engine` : décodage + pipeline audio ;
- `devices` : abstraction des sorties locales ;
- `controllers` : MPRIS / commandes système / intégrations OS ;
- `events` : événements remontés vers `tape-app`.

Le repo d'inspiration montre aussi deux frontières utiles :
- un canal de commandes vers le thread de lecture ;
- un canal d'événements en retour vers l'application ;
- une abstraction de device suffisamment étroite pour changer de backend sans refaire le player ;
- des contrôleurs système séparés du moteur audio proprement dit.

## Interfaces publiques

- `PlaybackService`
- `PlaybackCatalog`
- `PlaybackEvent`
- `PlaybackSnapshot`
- `ResolvedTrack`
- `ResolvedPlaybackSource`

État actuel :
- le player sait charger une queue, `play`, `pause`, `seek`, `skip`, `stop` ;
- il publie des événements et un snapshot courant ;
- il fait avancer la position à l'horloge ;
- il enregistre `record_listen` et `record_listening_time` dans le catalogue ;
- un premier backend audio natif existe via `rodio` ;
- un backend `dummy` reste disponible pour les tests et les environnements headless.

Choix actuel :
- pour obtenir rapidement un player réellement audible, le backend concret passe par `rodio` ;
- la séparation `session / backend audio / catalogue` reste assez propre pour évoluer plus tard vers une pile plus proche de l'approche `hummingbird` (`symphonia` + `cpal` + pipeline dédié).

Crates externes probables à évaluer :
- `symphonia` pour le décodage ;
- `cpal` pour la sortie audio ;
- `rubato` pour le resampling ;
- éventuellement une crate de ring buffer légère si nécessaire pour le pipeline.

## Ne doit pas faire

- décider des règles de merge ;
- porter la logique de réplication ;
- contenir la recherche du catalogue.

## TODO

- découpler l'horloge de session du futur moteur audio pour mieux traiter drift et underruns ;
- exposer volume, mute et éventuellement vitesse de lecture ;
- introduire la queue enrichie, shuffle, repeat et préchargement ;
- ajouter les contrôleurs système dans une couche dédiée ;
- décider si `rodio` reste suffisant ou s'il faut descendre vers `symphonia` + `cpal` pour plus de contrôle ;
- garder l'API de résolution de piste assez étroite pour ne pas aspirer le catalogue dans le player.
