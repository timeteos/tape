# `tape-import`

But :
- scanner des fichiers audio locaux ;
- extraire les métadonnées utiles ;
- identifier le contenu par hash stable ;
- produire un plan d'import que l'application peut valider puis insérer.

Cette couche correspond à ce que le repo d'inspiration sépare entre découverte de fichiers et décodage de métadonnées. L'écriture dans la base appartient à `tape-app` / `Library`.

Interfaces :
- `scan_path(path)` pour lancer un scan récursif sur un fichier ou dossier ;
- `ImportPlan` pour inspecter les pistes candidates, chemins ignorés et erreurs ;
- `ImportTrackCandidate` pour représenter les métadonnées et le blob détectés pour un fichier audio.

Découpage interne visé :
- `discover` : parcours filesystem et filtrage ;
- `decode` : lecture des métadonnées ;
- `ingest` : production des enregistrements métier ;
- `checkpoint` : état local pour éviter les rescans inutiles ;
- `watch` : surveillance locale en temps réel.

Le repo d'inspiration est utile ici parce qu'il sépare aussi :
- les commandes de scan ;
- les événements de progression ;
- les checkpoints de scan ;
- la résolution des dossiers manquants et des rescans forcés.

Tape n'a pas besoin de recopier cette API, mais gagnera à garder cette séparation entre moteur d'import, politique locale de scan et remontée d'événements.

Contraintes :
- le chemin local reste dans le plan ; le catalogue décide ensuite quoi en faire ;
- l'identité de contenu repose sur `BlobId` et `TrackId` dérivés du hash BLAKE3 ;
- les fichiers non audio sont ignorés explicitement plutôt que traités comme des erreurs.

État actuel :
- import récursif fonctionnel ;
- lecture des métadonnées via `lofty` ;
- production d'un plan d'import sans écriture dans la base.

Crates externes probables à évaluer pour la suite :
- `lofty` pour les tags audio ;
- `notify` pour la surveillance de dossiers ;
- `postcard` pour des checkpoints binaires légers si le scan incrémental sort de la base ;
- éventuellement `infer` ou une logique équivalente si l'extension du fichier devient insuffisante.
