# tape-playback

## But

Sous-système de lecture audio locale.

## Possède

- commandes de lecture ;
- événements de lecture ;
- futur moteur de queue et de préchargement.

## Interfaces publiques

- `PlaybackCommand`
- `PlaybackEvent`
- `AudioOutput`

## Ne doit pas faire

- décider des règles de merge ;
- porter la logique de réplication ;
- contenir la recherche du catalogue.

