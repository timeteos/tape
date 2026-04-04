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

- commandes de lecture ;
- événements de lecture ;
- futur moteur de queue et de préchargement.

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

- `PlaybackCommand`
- `PlaybackEvent`
- `AudioOutput`
- à terme, probablement une façade `PlaybackService` ou équivalent pour éviter d'exposer trop de détails de threading.

Crates externes probables à évaluer :
- `symphonia` pour le décodage ;
- `cpal` pour la sortie audio ;
- `rubato` pour le resampling ;
- éventuellement une crate de ring buffer légère si nécessaire pour le pipeline.

## Ne doit pas faire

- décider des règles de merge ;
- porter la logique de réplication ;
- contenir la recherche du catalogue.
