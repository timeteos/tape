# `tape-import`

But :
- scanner des fichiers audio locaux ;
- extraire les métadonnées utiles ;
- identifier le contenu par hash stable ;
- injecter de nouvelles pistes dans le `catalog` ;
- mettre à jour l'état local des blobs pour les fichiers présents sur l'appareil.

Cette couche correspond à ce que le repo d'inspiration sépare entre découverte de fichiers, décodage de métadonnées et écriture dans la base. C'est une bonne frontière à conserver.

Interfaces :
- `import_path(&CatalogEngine<_>, path)` pour lancer un import récursif sur un fichier ou dossier ;
- `ImportSummary` pour inspecter ce qui a été importé, rafraîchi, ignoré, dupliqué ou en erreur ;
- `ImportItemOutcome` pour comprendre le sort de chaque fichier audio reconnu.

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
- le chemin local reste dans `tape-store` via `BlobCacheEntry` ;
- l'identité de contenu repose sur `BlobId` et `TrackId` dérivés du hash BLAKE3 ;
- les fichiers non audio sont ignorés explicitement plutôt que traités comme des erreurs.

État actuel :
- import récursif fonctionnel ;
- lecture des métadonnées via `lofty` ;
- détection de doublons et de renommages locaux déjà branchée.

Crates externes probables à évaluer pour la suite :
- `lofty` pour les tags audio ;
- `notify` pour la surveillance de dossiers ;
- `postcard` pour des checkpoints binaires légers si le scan incrémental sort de la base ;
- éventuellement `infer` ou une logique équivalente si l'extension du fichier devient insuffisante.
